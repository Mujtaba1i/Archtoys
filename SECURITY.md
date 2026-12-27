# Security

## Reporting a problem

Please don't open a public issue for a security problem. Report it privately instead:

1. Open the [Security tab](https://github.com/Mujtaba1i/Archtoys/security) of the repository.
2. Click **Report a vulnerability**.
3. Describe what you found, how to repeat it, and which version of Archtoys you used (Settings shows it).

Only you and the maintainer see the report. Once it's fixed, the release notes can thank you, if you like.

## Which versions get fixes

Only the latest release. Archtoys tells you when a new one is out, and the Update button installs it.

## What counts

For example:

- a way to run code or commands through Archtoys, its right-click menus or its command line
- the Text Extractor history or pictures readable without the key Archtoys keeps
- the updater installing something that isn't an Archtoys release
- a link opened without your click, from QRunner or anywhere else
- anything Archtoys sends over the network that the [Privacy](README.md#privacy) section doesn't mention

## Checking a download

Every file on a release comes with signed proof of where it was built. With the [GitHub CLI](https://cli.github.com):

```sh
gh attestation verify archtoys-linux-x86_64.tar.gz --repo Mujtaba1i/Archtoys
```

It says whether the file was built by this repository's release workflow, from which commit.
