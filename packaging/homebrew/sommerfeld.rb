# SPDX-License-Identifier: MPL-2.0
# SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
# Template: {{VERSION}}, {{URL}} and {{SHA256}} come from a stable release.
cask "sommerfeld" do
  version "{{VERSION}}"
  sha256 "{{SHA256}}"

  url "{{URL}}"
  name "Sommerfeld"
  desc "Open-source antenna engineering tool"
  homepage "https://github.com/brentius/sommerfeld"

  depends_on arch: :arm64

  app "Sommerfeld.app"

  zap trash: [
    "~/Library/Application Support/org.sommerfeld.app",
    "~/Library/Caches/org.sommerfeld.app",
  ]
end
