cask "bloodpaper" do
  version "1.0.0"
  # Replace this placeholder with the published DMG SHA-256 from SHA256SUMS.txt on release.
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/azixxxxx/bloodpaper/releases/download/v#{version}/Bloodpaper-#{version}-macos-arm64.dmg"
  name "Bloodpaper"
  desc "Live wallpaper engine and real-time clay.h GPU Effects Studio, built in Rust"
  homepage "https://github.com/azixxxxx/bloodpaper"

  depends_on macos: ">= :sequoia"
  depends_on arch: :arm64

  app "Bloodpaper.app"
  binary "#{appdir}/Bloodpaper.app/Contents/MacOS/bloodpaper"

  uninstall launchctl: "io.bloodpaper.daemon"

  zap trash: [
    "~/Library/Application Support/Bloodpaper",
    "~/Library/Caches/Bloodpaper",
    "~/Library/LaunchAgents/io.bloodpaper.daemon.plist",
    "~/.config/bloodpaper",
  ]

  caveats <<~EOS
    Bloodpaper is distributed under LicenseRef-MITNC-1.0 (source-available, noncommercial).
    The app bundle is ad-hoc signed without a paid Apple Developer certificate.
    If macOS Gatekeeper blocks the first launch, clear the quarantine attribute:
      xattr -dr com.apple.quarantine "#{appdir}/Bloodpaper.app"
  EOS
end
