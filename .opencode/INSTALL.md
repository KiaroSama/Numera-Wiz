# Numera Wiz in OpenCode

Start OpenCode from the repository or extracted portable plugin root. That directory is the base for `./skills` in `.opencode/opencode.json`. If you work from another workspace, copy both `skills/numera-wiz/` and `skills/numera-wiz-ffmpeg/` into that project's `.opencode/skills/` directory instead.

Use one route per workspace and confirm both `numera-wiz` and `numera-wiz-ffmpeg` load in a fresh session. Configure the `numera-wiz` MCP bridge (`numera-wiz --access-profile agent bridge --transport stdio` or loopback Streamable HTTP on port `1578`) in your local OpenCode MCP settings when you want live tool execution.
