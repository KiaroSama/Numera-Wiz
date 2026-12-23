# Numera Wiz in Hermes

Open the repository or extracted portable plugin directory in a Hermes version that discovers root `skills/`, or copy both `skills/numera-wiz/` and `skills/numera-wiz-ffmpeg/` to a trusted project's `.hermes/skills/`. Use one route per workspace.

Configure the `numera-wiz` MCP server separately using `.mcp.json` (stdio, `--access-profile agent bridge --transport stdio`) or the optional loopback Streamable HTTP bridge on port `1578` documented in `docs/agents/README.md`.

In a fresh session, list the skills and open both `numera-wiz` and `numera-wiz-ffmpeg` to confirm their references and templates are available.
