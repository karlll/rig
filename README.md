# rig

A small agent harness in Rust. rig gives a language model a task, runs the tools the model
asks for and feeds the results back, until the model answers (the ReAct loop). It builds
for macOS and for waos, an operating system in the browser, and calls models through the
valet proxy, so it never holds a provider key.

Every run ends: a loop that does not converge is stopped with a stated reason. And rig is
frugal with memory and storage.

**Status:** bootstrap; nothing built yet. See [`docs/PLAN.md`](docs/PLAN.md) for the
milestones and [`docs/architecture.md`](docs/architecture.md) for the design.
