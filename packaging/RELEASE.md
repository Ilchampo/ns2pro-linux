# Debian 13 amd64 release checklist

**v1.0.0 is on hold.** Keep the preview label until the official controller
passes the four physical test plans on stock Debian 13 amd64. CI never
creates a tag or a GitHub release. Use ILC-26 as the release record.

## Rehearse on a preview

Use a successful CI build. Keep the original package and checksum together
in a clean directory. Record the full source revision from the checkout
that built the artifact. A pull request workflow can build a temporary
merge commit. Use the actual build revision for the rehearsal.

Run [verify-deb](verify-deb) from the artifact directory, giving it the
expected package version and full Git revision. For another download,
supply the original digest as the third argument. Compare against the
trusted run before installing. Follow the [desktop checks](TESTING.md)
for a fresh install, recovery, upgrade, removal and reinstall. The [user
guide](README.md) covers connections, diagnostics and access.

Keep one record per build in Linear. Include the CI URL, source revision,
package version, SHA-256, date, OS, kernel, BlueZ, GTK, hardware and firmware
when known, clients, failures and recovery. Link evidence from each issue.

| Gate | Required evidence |
| --- | --- |
| ILC-21 package procedure | Fresh desktop installation, both demos, one user daemon, upgrade and cleanup |
| ILC-22 USB | Both startup orders, mapped controls, independent gameplay and held-button unplug |
| ILC-23 Bluetooth | Discovery, connection, play, sleep, adapter loss, suspend, reconnect and forget |
| ILC-24 power | Discharge, charging, full on external power, unknown data, stale readings and verified precision |
| ILC-25 reliability | Ten reconnects and 30 continuous minutes per transport, handoffs, charge-only power, Steam comparison and one action per press |

A demo, synthetic fixture or VM cannot establish physical compatibility.
Record release blockers, preserve sanitized regression cases, fix and
retest. Keep controller identifiers and raw logs private. Leave Ubuntu and
Linux Mint unverified pending their own validation.

## Prepare the final candidate after hardware passes

1. Review all four issue records, fixes and tests. Integrate the approved
   changes. Resolve any remaining release blockers before dropping the
   preview designation.
2. Set the workspace version to `1.0.0`. Refresh `Cargo.lock` with
   `cargo check --workspace --offline` in a populated build environment.
   Review the diff for unintended dependency changes. Prepend a dated
   `ns2pro-linux (1.0.0) trixie` entry to `packaging/debian/changelog`.
   Update the Debian control description, installed guide, project README
   and daemon docs with the measured support, limitations and download URL.
   Replace pending and experimental statements only where verified.
3. The builder derives the channel from the committed changelog. Preview
   versions get a commit timestamp. Plain versions must match both Rust
   binaries and use release metadata. They go to `target/stable/`.
   Neither a branch name nor a tag changes the package version.
4. Review and merge the final changes. Use the successful **main push**
   run for the intended commit. Download its exact package once. In the
   repository root set `run` to that run ID and `revision` to the reviewed
   full commit ID, then execute the following in Bash.

```bash
set -euo pipefail
git fetch origin main
test "$(git rev-parse origin/main)" = "$revision"
test "$(git rev-parse HEAD)" = "$revision"
test -z "$(git status --porcelain)"
test "$(gh run view "$run" --json event,headBranch,headSha,conclusion \
  --jq '[.event,.headBranch,.headSha,.conclusion] | join(" ")')" = "push main $revision success"
work=$(mktemp -d)
verify="$PWD/packaging/verify-deb"
file=ns2pro-linux_1.0.0_amd64.deb
gh run download "$run" --name debian-13-amd64-stable --dir "$work/candidate"
(cd "$work/candidate" && "$verify" 1.0.0 "$revision")
cp packaging/RELEASE-NOTES.md "$work/notes.md"
echo "$work"
```

Save these paths and the package digest in the release record. On this
exact pair repeat the clean desktop checks and the four physical plans.
Run the regression cases again. Record every result against the actual
revision and digest. A changed package needs a new record. Keep the
accepted bytes for upload. Rebuilding after testing invalidates that link.

## Publish only after final approval

Stop here until ILC-22 through ILC-25 are complete, all final checks pass
and publication is authorized. Complete the **copy** of the release notes
with verified versions, counts, power limits, fixes, known issues and SHA-256.
Remove draft instructions and placeholders. Use public links for readers.

In the same checkout and shell, set `accepted` to the independently recorded
64-character package SHA-256. Review that the tag and release do not already
exist. Stop on any conflict or failed command. Never move a published tag.

```bash
(cd "$work/candidate" && "$verify" 1.0.0 "$revision" "$accepted")
git tag -a v1.0.0 "$revision" -m "NS2Pro Linux v1.0.0"
git push origin refs/tags/v1.0.0
test "$(git ls-remote origin 'refs/tags/v1.0.0^{}' | cut -f1)" = "$revision"
gh release create v1.0.0 --verify-tag --draft --title "NS2Pro Linux v1.0.0" \
  --notes-file "$work/notes.md" "$work/candidate/$file" "$work/candidate/$file.sha256"
```

Inspect the draft, release notes and both asset names before publishing.
After publishing download both files into a fresh directory.

```bash
gh release edit v1.0.0 --draft=false --latest
gh release download v1.0.0 --dir "$work/published" -p "$file" -p "$file.sha256"
(cd "$work/published" && "$verify" 1.0.0 "$revision" "$accepted")
cmp "$work/candidate/$file" "$work/published/$file"
cmp "$work/candidate/$file.sha256" "$work/published/$file.sha256"
gh release view v1.0.0 --json url,isDraft,tagName,assets
```

Check the public page and install the downloaded artifact on a clean
desktop. Confirm both demos and the installed revision. Add the public
release URL, tag target, checksum and post-publication results to ILC-26.
Keep the issue open on any discrepancy.
