# Distribution via TestFlight

The `ios` workflow builds on a GitHub-hosted macOS runner and, when started manually ("Run workflow") or by its monthly schedule, signs the app and uploads it to TestFlight. TestFlight builds expire after 90 days, which is why the schedule rebuilds monthly.

## One-time setup

1. Join the Apple Developer Program.
2. In App Store Connect, create an app with your bundle ID.
3. In App Store Connect → Users and Access → Integrations, create an API key with the Admin role (needed for automatic signing).
4. In your GitHub fork, set:
   - variable `BUNDLE_ID`: the bundle ID from step 2
   - variable `DEVELOPMENT_TEAM`: your team ID
   - secrets `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_KEY_P8` (the contents of the .p8 file)
5. Actions → ios → Run workflow. The build appears in TestFlight after Apple's processing.

## Notes

- Pushes and pull requests only build for the simulator, without signing.
- GitHub's macOS arm64 runners are sometimes not available ("job was not acquired"); re-run the job.
