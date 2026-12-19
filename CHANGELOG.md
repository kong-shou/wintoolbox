# Changelog

## [Unreleased]

- Starter/core edition layout: separated top-level `toolbox/` (core & frontend) and `plugins/` (extensions).
- Retained `plugins/window-closer/` as a minimal example plugin alongside `plugins/_template/` and dynamic `.dll` loading.
- Allowed packaging portable archives and GitHub releases with zero dynamic `.dll` plugins present.
- Updated `xtask new-plugin`, scripts, CI workflows, and documentation for the new layout.

## [0.1.0]

- Initial WinToolbox release (GUI + CLI + plugin runtime + scheduler + logging + backup/restore).
