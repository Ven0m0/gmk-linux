# Agent instructions

Read `PLAN.md` completely before changing code. It is the authoritative product specification.

- Implement the plan incrementally; start with USB descriptor inspection and protocol decoding before adding mapping or uinput output.
- Keep USB transport, packet decoding, mapping, configuration, and output isolated in their own modules.
- Verify the real device descriptors and capture real input reports. Treat the legacy protocol details in `PLAN.md` as hypotheses until confirmed on hardware.
- Do not copy source code from the reference repository; its reviewed tree did not expose a license file. Reimplement behavior independently.
- Linux uses uinput; Windows uses SendInput (keyboard) and ViGEmBus (gamepad) (user decision 2026-12-15). Do not use Wine, a Windows compatibility layer, a GUI, or a kernel module of our own.
- Do not run the application as root. Provide narrowly scoped udev access and document `/dev/uinput` permissions.
- Avoid async runtimes, busy loops, unnecessary threads, smoothing, logging on the input hot path, and duplicate uinput events.
- Handle unplug, errors, Ctrl-C, and shutdown by releasing USB resources and neutralizing all virtual input state.
- Add unit tests for protocol decoding and mapping before implementing hardware-dependent behavior.
- After each coherent change, run `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, and `cargo test`.
- Do not claim hardware support is verified unless it has been tested with a physical GMK device. Record hardware test status in `README.md`.
- Keep dependencies minimal and use the current documented APIs for the versions resolved in `Cargo.lock`.


<!-- headroom:memory-instructions -->
## Memory

Use the `headroom_memory` MCP server for persistent cross-session knowledge.

**Before** answering questions about prior decisions, conventions, project context,
architecture, user preferences, org info, codenames, debugging history, or anything
from past sessions — call `memory_search` first.

**After** making durable decisions, discovering conventions, or learning important
facts — call `memory_save` to persist them for future sessions.

Memory is your first source of truth for anything not visible in the current conversation.
