//! `foundry doctor` — check that this machine can build and run QNX 8.0.

use std::io::IsTerminal;
use std::time::Duration;

use anyhow::Result;
use clap::Args;
use foundry_core::doctor::{self, fix, Host};

use super::Context;

#[derive(Args, Debug)]
pub struct DoctorArgs {
    /// Offer to repair what can be repaired (paths, rustup targets).
    #[arg(long)]
    pub fix: bool,

    /// Apply fixes without asking. Use with --fix.
    #[arg(long)]
    pub yes: bool,

    /// Skip the two network checks.
    #[arg(long)]
    pub offline: bool,
}

pub async fn run(args: &DoctorArgs, ctx: &Context) -> Result<i32> {
    // §12.1.5: FOUNDRY_MOCK_ENV substitutes a descriptor-built Host
    // (integration tests); absent the variable, the real machine.
    let mut host = match std::env::var("FOUNDRY_MOCK_ENV") {
        Ok(path) if !path.is_empty() => doctor::host_from_mock_file(std::path::Path::new(&path))?,
        _ => Host::system(&ctx.config),
    };
    host.network = !args.offline;
    let image = ctx.config.qemu.image.clone();

    let spinner = Spinner::start(!ctx.json && !ctx.quiet);
    let report = doctor::diagnose(&host, image.as_deref()).await;
    spinner.stop().await;

    if ctx.json {
        let timestamp = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        println!("{}", report.to_json(env!("CARGO_PKG_VERSION"), &timestamp));
    } else if ctx.quiet {
        println!("{}", report.verdict().as_str());
    } else {
        print!("{}", report.render(ctx.color, false));
    }

    // --fix prints human text, so it stays off in JSON mode (spec 2.13.1:
    // one JSON object only, no other stdout text) and in quiet mode.
    if args.fix && !ctx.json && !ctx.quiet {
        offer_fixes(&report, &host, args.yes).await?;
    }

    Ok(report.verdict().exit_code())
}

async fn offer_fixes(report: &doctor::DoctorReport, host: &Host, yes: bool) -> Result<()> {
    let planned = fix::plan(report, host);
    if planned.is_empty() {
        println!("\nNo automatic fixes are available for the problems above.");
        return Ok(());
    }

    println!("\nAutomatic fixes available:");
    for (index, one) in planned.iter().enumerate() {
        println!("  {}. {}", index + 1, one.description);
    }

    if !yes && !confirm()? {
        println!("Nothing was changed.");
        return Ok(());
    }

    for one in &planned {
        match fix::apply(one, host).await {
            Ok(done) => println!("  done: {done}"),
            Err(err) => println!("  failed: {err:#}"),
        }
    }
    println!("\nRe-run `foundry doctor` to confirm the result.");
    Ok(())
}

fn confirm() -> Result<bool> {
    use std::io::Write;

    print!("Apply these fixes? [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    let answer = answer.trim().to_lowercase();
    Ok(answer == "y" || answer == "yes")
}

/// A one-line spinner while the checks run (spec 2.12.3).
struct Spinner {
    handle: Option<tokio::task::JoinHandle<()>>,
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Spinner {
    fn start(enabled: bool) -> Self {
        if !enabled || !std::io::stderr().is_terminal() {
            return Self {
                handle: None,
                cancel: None,
            };
        }
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
        let handle = tokio::spawn(async move {
            let frames = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
            let mut index = 0usize;
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    _ = tokio::time::sleep(Duration::from_millis(100)) => {
                        eprint!("\r{} checking environment...", frames[index % frames.len()]);
                        index += 1;
                    }
                }
            }
            eprint!("\r{}\r", " ".repeat(40));
        });
        Self {
            handle: Some(handle),
            cancel: Some(tx),
        }
    }

    async fn stop(mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
        if let Some(handle) = self.handle.take() {
            // Wait so the spinner line is cleared before the report prints.
            let _ = handle.await;
        }
    }
}
