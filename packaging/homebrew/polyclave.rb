class Polyclave < Formula
  desc "Polyclave command-line daemon"
  homepage "https://github.com/polyclave/polyclave"
  # Replace the URL and checksum with values from the release.
  url "https://example.com/REPLACE_WITH_RELEASE_TARBALL.tar.gz"
  sha256 "REPLACE_WITH_RELEASE_SHA256"
  version "0.0.0"

  def install
    bin.install "bin/polyclaved"
  end

  def caveats
    <<~EOS
      Run polyclaved setup to configure your MCP clients.
      Optionally run polyclaved service install to start the daemon at login.
    EOS
  end

  test do
    assert_match "polyclaved", shell_output("#{bin}/polyclaved setup --help")
  end
end
