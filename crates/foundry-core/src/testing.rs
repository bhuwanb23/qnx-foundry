//! Test doubles for the injected process runner.
//!
//! Public so every module's tests can use the same fake instead of
//! starting real programs. Not part of the stable API.

use std::sync::Mutex;

use anyhow::{bail, Result};
use async_trait::async_trait;

use crate::proc::{CommandSpec, ProcessOutput, Runner};

/// A [`Runner`] that returns prepared outputs in order and records specs.
#[derive(Debug, Default)]
pub struct ScriptedRunner {
    queue: Mutex<Vec<ProcessOutput>>,
    calls: Mutex<Vec<CommandSpec>>,
}

impl ScriptedRunner {
    /// Creates a runner that answers with `outputs` in order.
    pub fn new(outputs: Vec<ProcessOutput>) -> Self {
        Self {
            queue: Mutex::new(outputs),
            calls: Mutex::new(Vec::new()),
        }
    }

    /// Creates a runner that always fails the test when used.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Command specs that were run, in order.
    pub fn calls(&self) -> Vec<CommandSpec> {
        self.calls.lock().expect("lock").clone()
    }

    /// Number of commands that were run.
    pub fn call_count(&self) -> usize {
        self.calls.lock().expect("lock").len()
    }
}

#[async_trait]
impl Runner for ScriptedRunner {
    async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput> {
        self.calls.lock().expect("lock").push(spec.clone());
        let mut queue = self.queue.lock().expect("lock");
        if queue.is_empty() {
            bail!(
                "scripted runner ran out of responses (command: {})",
                spec.display()
            );
        }
        Ok(queue.remove(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn returns_outputs_in_order_and_records_calls() {
        let runner = ScriptedRunner::new(vec![
            ProcessOutput {
                exit_code: Some(0),
                stdout: "one".into(),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(1),
                stdout: "two".into(),
                ..Default::default()
            },
        ]);
        let first = runner.run(&CommandSpec::new("x")).await.unwrap();
        let second = runner.run(&CommandSpec::new("x")).await.unwrap();
        assert_eq!(first.stdout, "one");
        assert_eq!(second.stdout, "two");
        assert_eq!(runner.call_count(), 2);
    }

    #[tokio::test]
    async fn running_out_of_responses_is_a_clear_error() {
        let err = ScriptedRunner::empty()
            .run(&CommandSpec::new("x"))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("ran out of responses"));
    }
}
