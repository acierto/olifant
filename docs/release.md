# Releasing Olifant

## Rules that must not be broken again

1. **A Download button downloads.** Every download button on the website (hero, nav, install
   section, closing banner) is a plain link to a stable file name on
   `https://github.com/acierto/olifant/releases/latest/download/`. A click starts the file. It never
   opens the releases page, never scrolls to another section, and the page never calls the GitHub
   API to find the file. `scripts/check-site.sh` enforces this and runs before every Pages deploy.
2. **Stable names.** Each release carries version-free copies of its files
   (`Olifant-macos-arm64.dmg`, `olifant_amd64.deb`, `olifant_arm64.deb`,
   `olifant-linux-x86_64.tar.gz`, `olifant-linux-aarch64.tar.gz`, `olifant-windows-x64.zip`,
   `olifant-windows-arm64.zip`). `scripts/release-aliases.sh` makes them; the release workflow
   uploads them. Do not rename them: the website links to them.
3. **macOS is signed and notarized.** GitHub's runners cannot sign, so after the workflow publishes a
   release, build on a Mac that has the Developer ID Application certificate and the `olifant`
   notarytool profile, then upload over the unsigned files (both the versioned file and its alias):

   ```
   ./scripts/package-macos.sh
   cp dist/Olifant-X.Y.Z-macos-arm64.dmg dist/Olifant-macos-arm64.dmg
   gh release upload vX.Y.Z dist/Olifant-X.Y.Z-macos-arm64.dmg dist/Olifant-X.Y.Z-macos-arm64.dmg.sha256 dist/Olifant-macos-arm64.dmg --clobber
   ```

## Steps

1. Bump `version` in `Cargo.toml`, commit, tag `vX.Y.Z`, push the commit and the tag.
2. Wait for the release workflow to publish; check the asset list.
3. Sign the macOS file as above.
