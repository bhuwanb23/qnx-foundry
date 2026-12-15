# Templates: organization, versioning, and adding a new one

Spec: `docs/plan/phase_3.md`, sections 3.9.1 to 3.9.3.

## Layout (3.9.2)

```
templates/
  common/      shared files, used by every family
    foundry-scaffold.txt    version record written into each project
    gitignore
    qemu-boot.sh, qemu-stop.sh
    toolchain-qnx.cmake     the QNX CMake toolchain (app/resmgr/service)
  app/         src-main.c, CMakeLists.txt, Makefile, README.md
  resmgr/      src-main.c, src-attr.h, src-attr.c, CMakeLists.txt, Makefile, README.md
  service/     src-main.c, client-main.c, buildfile-snippet.txt, CMakeLists.txt, Makefile, README.md
  port/        PORTING.md, README.md, per-upstream files, toolchain-qnx.cmake
```

Rules:

- One folder per template family. Build-system variants inside a family
  are separate files (`CMakeLists.txt` vs `Makefile`), picked by the
  engine in `crates/foundry-core/src/scaffold/engine.rs`.
- Content identical across all families lives once in `common/` and is
  rendered from there (`common/…` template names in `engine.rs`).
- The `port` toolchain is the exception: it stays in `port/` because it
  carries extra porting settings (target triple, arch tools, warning
  silencing) the other families do not need.

## Versioning (3.9.1)

- `TEMPLATE_VERSION` in `crates/foundry-core/src/scaffold/mod.rs` is
  the version of the built-in templates. It is separate from the tool
  version (`foundry_version`).
- Every generated project records it in two places:
  - a comment in the generated `README.md`
    ("Template version: …")
  - `.foundry-scaffold.txt`, the metadata file in the project root
    (`template_version=…`, plus tool version, template, name, date,
    exact command, SDP version, arch, build system, and family fields)
- Tests in `engine.rs` (`version_record_and_readme_name_template_version`,
  `port_defaults_render_every_file`) fail if the rendering disappears.
- Bump `TEMPLATE_VERSION` when template output changes in a way a user
  with an older scaffold would want to know about.

## Adding a new template (3.9.3)

1. Create `templates/<name>/` with the family files. Write them in
   Tera syntax. Keep Unix line endings; the engine normalizes output.
   Put shared content in `common/` instead of copying it.
2. Embed the files in `engine.rs` (`include_str!` constants) and
   register them in `build_tera` under names like `<name>/src/main.c`.
   Render them in `render_all` with an output path and a short label.
   Mark scripts `executable = true`.
3. Register the name in the template registry: add a variant to
   `TemplateKind` in `mod.rs` (`as_str`, `description`, `all()`,
   `FromStr`). `TemplateKind::all()` is the registry; the CLI menu,
   help text, and error lists all read it.
4. Add template-specific context variables if needed: fields on
   `ScaffoldContext`, defaults in `build`, validation in
   `validate_context`, and `ctx.insert(...)` in `to_tera_context`.
   Family fields in `common/foundry-scaffold.txt` are added behind
   `{% if template_kind == \"<name>\" %}`.
5. Add validation for any new command-line flags: clap args in
   `crates/foundry-cli/src/commands/scaffold.rs` (`ScaffoldArgs`,
   `resolve`), option fields on `ScaffoldOptions`, and value checks
   in `validate_context` (bad values give a clear message, with the
   rule named).
6. Write a test that generates the template and verifies it:
   `render_all` in-memory is enough for the suite
   (`<name>_defaults_render_every_file` pattern in `engine.rs`),
   asserting the file list, substituted values, and no raw `{{`.
   On a machine with an SDP, also run the real build:
   `foundry scaffold <name> demo --build-test` must report
   "passed: generated project compiles". Without an SDP, say so —
   never claim a QNX compile you did not run.
7. If the change alters generated output, bump `TEMPLATE_VERSION`.
