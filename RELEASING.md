# Releasing

1. Once: store the private key as the repository secret `LEKHA_SIGNING_KEY` (the PEM file, never committed).
   Its public half is `assets/update.pub`. Losing the key means installed copies can no longer update themselves.
2. Once: publish the Thai model under the tag `models-v1` with `--latest=false`, so the updater never mistakes it
   for a program release. Files: `thai-text-encoder.onnx`, `thai-text-decoder.onnx`, `thai-text-vocab.json`.
   Their hashes are pinned in `src/hwr.rs`; `tools/export.py` and `tools/quant.py` show how they were made.
3. Set the version in `Cargo.toml`, `packaging/PKGBUILD` and `packaging/Info.plist`, commit, then push the tag `v<version>`.
   The workflow builds, tests, signs `SHA256SUMS` and publishes.

The updater accepts a release only if the signature is valid, the signed version matches the tag, and it is newer.

`install.sh` and `install.ps1` take the newest release, so keep the file names in the workflow as they are. Every
build installs and removes its own result with them before it is kept.

## Measuring the reader

After changing recognition, compare against the last numbers with simulated pens (three hands, about a minute each):

```sh
ONLY=calibrated cargo test -- --ignored --nocapture measure_
```

`ONLY=words` leaves out personal letters, `ONLY="before 0.3"` the word lists as well.
