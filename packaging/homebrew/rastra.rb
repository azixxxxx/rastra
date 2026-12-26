cask "rastra" do
  version "1.0.0"
  # Replace this placeholder with the published DMG SHA-256 from SHA256SUMS.txt on release.
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/azixxxxx/bloodpaper/releases/download/v#{version}/Rastra-#{version}-macos-arm64.dmg"
  name "Rastra"
  desc "Live wallpaper engine and real-time clay.h GPU Effects Studio, built in Rust"
  homepage "https://github.com/azixxxxx/bloodpaper"

  depends_on macos: ">= :sequoia"
  depends_on arch: :arm64

  app "Rastra.app"
  binary "#{appdir}/Rastra.app/Contents/MacOS/rastra"

  uninstall launchctl: "io.rastra.daemon"

  zap trash: [
    "~/Library/Application Support/Rastra",
    "~/Library/Caches/Rastra",
    "~/Library/LaunchAgents/io.rastra.daemon.plist",
    "~/.config/rastra",
  ]

  caveats <<~EOS
    Rastra is distributed under LicenseRef-MITNC-1.0 (source-available, noncommercial).
    The app bundle is ad-hoc signed without a paid Apple Developer certificate.
    If macOS Gatekeeper blocks the first launch, clear the quarantine attribute:
      xattr -dr com.apple.quarantine "#{appdir}/Rastra.app"
  EOS
end
