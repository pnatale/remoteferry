#!/bin/sh
# Build the Rust core, archive the app and upload it to App Store Connect
# (TestFlight). Signing is done at export with the team's Apple Distribution
# certificate (created by Xcode if missing), so no registered device is needed.
# The build number is raised by App Store Connect.
set -e
cd "$(dirname "$0")/.."
sh ios/build-rust.sh
CACHE="$HOME/Library/Caches/RemoteFerry"
rm -rf "$CACHE/RemoteFerry.xcarchive"
xcodebuild -project ios/RemoteFerry.xcodeproj -scheme RemoteFerry -configuration Release \
  -destination 'generic/platform=iOS' -derivedDataPath "$CACHE/DerivedData" \
  -archivePath "$CACHE/RemoteFerry.xcarchive" CODE_SIGNING_ALLOWED=NO archive
xcodebuild -exportArchive -archivePath "$CACHE/RemoteFerry.xcarchive" \
  -exportOptionsPlist ios/ExportOptions.plist -exportPath "$CACHE/export" -allowProvisioningUpdates
