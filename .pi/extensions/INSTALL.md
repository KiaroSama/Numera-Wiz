# Numera Wiz in Pi

Copy both `skills/numera-wiz/` and `skills/numera-wiz-ffmpeg/` into the selected project's `.agents/skills/` directory, or point a local Pi package config at `./skills`. Use one route per workspace and confirm both skill IDs appear in a fresh session.

Configure the `numera-wiz` MCP bridge separately (`numera-wiz --access-profile agent bridge --transport stdio`, or loopback Streamable HTTP on port `1578` with a scoped bearer token file). This directory contains installation notes only, not an executable Pi extension.
