cask "bloodpaper" do
  arch arm: "arm64"

  version "1.0.0-rc1"
  sha256 :no_check

  url "https://github.com/azixxxxx/bloodpaper/releases/download/v#{version}/Bloodpaper-#{version}-macos-#{arch}.dmg"
  name "Bloodpaper"
  desc "Cross-platform live wallpaper engine and real-time GPU Effects Studio"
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
    Bloodpaper is distributed as an ad-hoc signed open-source release without a paid Apple Developer certificate.
    If macOS Gatekeeper blocks the first launch, clear the quarantine attribute:
      xattr -d com.apple.quarantine /Applications/Bloodpaper.app
  EOS
end
