# Contributing

Thank you for helping. One person reviews every pull request, so the most useful
thing you can do is make yours quick to check. Often, that means testing someone
else's pull request instead of opening another.

**Using a coding agent?** It must follow [AGENTS.md](AGENTS.md). You're
responsible for what it posts: read the change and the description before they
go up.

## Never post

- **Anything from the game:** no files, code, shader dumps or disassembly
  ([docs/asset-policy.md](docs/asset-policy.md)). Screenshots must not be
  committed, but you can attach them to an issue.
- **Where to get the game:** don't ask for or share links or sources.
- **Private information:** check logs for your Windows user name and PC name.

## Reporting a problem

1. Check [docs/troubleshooting.md](docs/troubleshooting.md), then try the latest release.
2. Search the open and closed issues. If yours is open, add your logs and
   hardware there instead of opening another.
3. Otherwise, open one issue per problem, with the logs
   [docs/troubleshooting.md](docs/troubleshooting.md) names, your GPU, Windows
   version and release. The launcher's **Dev launch**, then **Report a
   problem**, fills these in.

Ask questions and share ideas in
[Discussions](https://github.com/Wallsy19/scorpion-emu/discussions). Keep issues for faults.

## Sending a pull request

1. Search the open pull requests for the same problem and the same files. If one
   already covers it, **test that one and post your results there**.
2. Comment `/claim` on the issue, if there is one, or open a draft pull request
   early. A claim only tells others you're working on it; it doesn't reserve the issue.
3. Make one change per pull request, on a branch from the latest `main`.
4. Fill in the template. If it fixes an issue, write `Fixes #123`. Start the title
   with tags such as `[bug]` or `[documentation]`: a bot turns those that match
   one of this repository's [labels](https://github.com/Wallsy19/scorpion-emu/labels) into labels.
5. Say what you tested and what you didn't. For speed claims, give before and
   after numbers from the same scene, settings and hardware.
6. Before opening another, update or close any of yours that conflict with `main`,
   and close any that are no longer needed.

**A green tick may come only from the label bot.** The build and tests passed only
if the `check` job of the `CI` workflow did.
