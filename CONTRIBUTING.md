# Contributing

Bug reports, test reports from your PC, translations and code are all welcome. English and Korean are easiest for us; any language is fine.

## The most useful thing you can do

Try it on your PC and [tell us what happened](https://github.com/Hyunki6040/multiseat-com/issues/new/choose), even if everything worked. We have one PC. You have a different one.

Attach the text from **Settings → Copy diagnostics**. Account names, user folders and serial numbers are blanked in it, but read it before you post it.

## Build

You need [Rust](https://rustup.rs/) with the GNU toolchain. Nothing else, and no Visual Studio.

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
rustup override set stable-x86_64-pc-windows-gnu
cargo test
.\package.cmd      # dist\multiseat-com.exe
```

`tools\install.ps1 -Pc2 "account of PC 2"` installs that build. After that, raising the version in `Cargo.toml` and running `package.cmd` updates the installed copy.

Tests marked `#[ignore]` touch real devices or play sound. Read the comment above one before you run it.

## Translations

The window speaks English, Korean, Japanese, Russian and Spanish. The texts are in `src/lang/*.txt`, one `English=translation` per line. `{1}` stands for a name or a number and must stay. Everything but English and Korean was written without a native speaker, so corrections are very welcome.

For a new language, copy a file, translate it and add a line to `TEXTS` in `src/lang.rs`. `cargo test` tells you what is missing.

## Pull request rules

1. **One pull request, one change.** A fix and a cleanup are two.
2. **Talk first if it is big.** Open an issue before a new feature, a new dependency or a new window. Small fixes need no ceremony.
3. **The smallest change that fully works wins.** Use what Windows or the standard library already has. `windows-sys` is the only dependency, and we like it that way.
4. **Nobody may be left without a keyboard.** PC 1 always keeps one keyboard and one mouse, and emergency recovery must always work. A change that can break this needs a test.
5. **Undo what you change.** Anything set on the PC while two people use it goes back when the service stops.
6. **Care with the service.** It runs as SYSTEM. It must not run or trust anything that a normal user can write.
7. **Leave a test** for logic that can go wrong. `cargo test` must pass.
8. **Say what you tested, and on what.** "Windows 11 Home, one monitor by USB-C, two hours" is worth more than "works".
9. **Your own work only.** Code must be yours, or under a license compatible with MIT with its source named. Do not submit code taken from commercial products.
10. **AI-written code is fine** if you read it, understand it and ran it. You answer the review questions, not the model.

Pull requests are merged by squash, so do not polish your commit history.

## How we talk

Jokes about siblings are welcome. Jokes at the expense of the person you are talking to are not. Be kind, criticise code and not people. Maintainers may remove comments and block accounts that ignore this.

## License

By contributing you agree that your contribution is released under the [MIT license](LICENSE).
