# Old and new commit ids

On 29 December 2026 the history of this repository was written again, to remove two attribution lines from the messages of two early commits. Every later commit got a new id. **No file, author or date changed,** and each tag names the same files as before.

- **The packages on crates.io before v0.10.2** name the old commit in their `.cargo_vcs_info.json`. This table leads to the one that is in the history now.
- **Merged pull requests** still show the old commits.
- **If you have a clone from before,** clone again, or fetch the tags with `git fetch --tags --force` and reset your branches. Do not merge an old branch: that would bring the old history back.

## Releases

| Version | Old commit | New commit |
|---|---|---|
| v0.1.0 | `305b264a95f556adfe92492dfe4e290c4077f6e6` | the same |
| v0.2.0 | `7c1eaf7fa4d69e5c1c8a79b1775e2419e9916009` | `a3780d371f01f349d39122a8ce4a5dd0d236ad28` |
| v0.2.1 | `a5975b793a45f2e135b5bb3e75fdb2acf8b9ab55` | `41dfd6cbdbe006342e00a9e7f3f593a9ddd779c7` |
| v0.3.0 | `425c80aa6e76cff573b3e206a64563de882580fc` | `34139608ce9bf221685e1245c0bdaf302c6019d0` |
| v0.3.1 | `2a9d7c1f38e5241c380975fb371ef3c6321154b9` | `eda4f0bb40175461bb97912b6af946ddd6ed7836` |
| v0.4.0 | `a65ee077d620563173bec8b3a04470c5913c9216` | `a86d3b96942470a78609a63099241180e06cd3cd` |
| v0.4.1 | `67f1551ae412d2a85ef9a8062569ddcc93c18fbe` | `2764242b9ec0cd3a2ad25c50c32522d8b73c1d4d` |
| v0.4.2 | `496da8f7cc5cb66bec78af5df88c84b04e942e63` | `8c7a7df997b0963dd14bab00d37d0fa00b7de757` |
| v0.5.0 | `14338201345bddfafd4ff1f7992047a2138a3d5d` | `ed22144255f88db5234e84e5c4583a07d862bdb7` |
| v0.5.1 | `004c768f8654090f420565c99f253c08519af21a` | `dddd33010355dc6bc48ca8a18b7a5f736d2c752f` |
| v0.5.2 | `5b80be184662f19164c7d9daa4bba6311367655b` | `2e5707c01ea84c700e863c26ff9a1d8903b7c46f` |
| v0.5.3 | `f6b292c73d5aa753c8f7396a4422ac697ba0f2d4` | `c01999cf037110d8e4a0fe07e2f7f35c599c9371` |
| v0.5.4 | `2d8263b4b8c915c53081388d2020e82d054f71f1` | `e6fb8b8e66f85649cdb5b233cd5373adee61cbef` |
| v0.6.0 | `32e9cc0c66f5e178f0288dcacf815edda4108015` | `ea0c1025bb69c67049cf8e58e31d63922fbe38eb` |
| v0.6.1 | `2a79f020fad5986bb18e0bfc2fa99625d1c1c878` | `f6fc700dea22719193b1009e963184c643832602` |
| v0.7.0 | `230456ddc0c02809c9145e7f70b69c3ad798450a` | `ea4448a44a186b25de07e5f9568947df246d8e59` |
| v0.7.1 | `396bcbf9b4aefe7d244bc7ed1194d7a6c6ab9644` | `7907542592c3ef4c03731b52293c4fb48495aae9` |
| v0.7.2 | `836b6693515b781fe056e2343b82ea1ae937863a` | `9c69c6ff8d23cdbce7e291b766dc6d48bd6ff30f` |
| v0.7.3 | `ac37f0aa8511b4bf7d5967a2915cb42c0cbd51af` | `a4bca44764e7f8b0fcbec237ec5d8606929e6d05` |
| v0.7.4 | `6173cba69f9d9f81dfae575f2f67bba870dfc561` | `2d47810d509acc733f23be60cb476272d4cf8e45` |
| v0.7.5 | `279a21159234a5ea1ea764f240ef38bea759bc29` | `aa4f3e8f713354672aff1da27141a480fed3844a` |
| v0.7.6 | `89a16b5befb4c41cc8b335feecfea871e77b7dee` | `fbf600cdace6260cd7198a2f1d9c6d335675be11` |
| v0.7.7 | `48b4537ee1825a1fa9531697b785ea0726e22099` | `a1dc166cfd9283e9863752c299bb86985a0b4af4` |
| v0.7.8 | `55198075e3afe83ad5fe26c3142e0f7246b7b15c` | `598fe8e94420b780435779d3fa5d905748036100` |
| v0.8.0 | `da17de7f90a6431fc90a43d95a83e1405257ef31` | `f1f0cdfba45564c2214607ae9db85f6aa2da7c0b` |
| v0.9.0 | `5d38d78524a4f6b5365d9f05c7397b259c665563` | `e70b82654755355e26244f3d0f03a06dcb9f788f` |
| v0.10.0 | `d1821c251354ce03e744e39b2f647a2563f4d6ee` | `1b7ba5149cfa4ba4379e4061d4680b45b2c409c0` |
| v0.10.1 | `e819b2e5c6bb0d1a2ee11ebdccf5745d5cdd54c4` | `0c1120a41cebbd6e9dc9bf598a7b9e88fb247ef3` |

## Commits that the documents name

| Old commit | New commit | Named in |
|---|---|---|
| `030ad77` | `ec6c11421a51` | `docs/acceptance.md` |
| `03d80ab` | `3d12d78ce3ef` | `docs/ordered2.md` |
| `07f92fc` | `eca0b1b64556` | `docs/acceptance.md`, `docs/ordered2.md`, `docs/releasing.md` |
| `5d38d78` | `e70b82654755` | `docs/dropped-ranges.md` |
| `61863f6` | `9cb5c9839871` | `docs/acceptance.md` |
| `7f94a03` | `01c2d0400354` | `docs/format-0.9-conditions.md` |
| `8b860c3` | `a5595630c13e` | `docs/acceptance.md` |
| `ace29f9` | `f1c470002cb6` | `docs/acceptance.md` |
| `c2f9782` | `11c7475f4c94` | `docs/ordered2.md`, `docs/performance.md` |
| `caa28c22` | `f959defa8c04` | `docs/performance.md` |
| `cd1b471` | `fc2b0afec67f` | `docs/acceptance.md`, `docs/performance.md` |
| `e70a28e` | `57646bba7b04` | `docs/acceptance.md` |
| `e97d8bb` | `7963d2eebb34` | `docs/performance.md` |
| `f05acec` | `f81c1678b09b` | `docs/performance.md` |
