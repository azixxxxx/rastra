cask "rastra" do
  version "2.3.0"
  # Placeholder SHA-256: inject the real DMG digest at release time via:
  #   python3 scripts/update-manifests.py --version 2.3.0 --checksums dist/release/SHA256SUMS.txt
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/azixxxxx/rastra/releases/download/v#{version}/Rastra-#{version}-macos-arm64.dmg"
  name "Rastra"
  desc "Live wallpaper engine and real-time clay.h GPU Effects Studio, built in Rust"
  homepage "https://github.com/azixxxxx/rastra"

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
    Rastra is distributed under MIT.
    The app bundle is ad-hoc signed without a paid Apple Developer certificate.
    If macOS Gatekeeper blocks the first launch, clear the quarantine attribute:
      xattr -dr com.apple.quarantine "#{appdir}/Rastra.app"
  EOS
end
