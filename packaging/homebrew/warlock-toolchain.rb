class WarlockToolchain < Formula
  desc "Repository intelligence toolchain: Lexicon, Arcana, Pitlord, Scribe, and the Warlock MCP server"
  homepage "https://github.com/Lokee86/warlock-toolchain"
  version "0.7.3"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.3/lexicon-arcana-bundle-0.7.3-darwin-aarch64.zip"
      sha256 "f27b9bc5e6316e116a40abe3a2f9b6663775ee77dd937d849ca19e98abf041d5"
    end
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.3/lexicon-arcana-bundle-0.7.3-darwin-x86_64.zip"
      sha256 "8db9348440a662d0daf112899c479082120beec09890e33be232ddc9fbd51e17"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.3/lexicon-arcana-bundle-0.7.3-linux-x86_64.zip"
      sha256 "144ed93171ec0a202bd7cc006c24d706f1a24769a7933ee0dd9a1352f4abcec8"
    end
  end

  def install
    libexec.install "bin", "adapters"
    (bin/"lexicon").write_env_script libexec/"bin/lexicon", {}
    (bin/"arcana").write_env_script libexec/"bin/arcana", {}
    (bin/"pitlord").write_env_script libexec/"bin/pitlord", {}
    (bin/"scribe").write_env_script libexec/"bin/scribe", {}
    (bin/"warlock-mcp").write_env_script libexec/"bin/warlock-mcp", {}
    man1.install Dir["share/man/man1/*.1"] if File.directory?("share/man/man1")
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/warlock-mcp --version")
    assert_match version.to_s, shell_output("#{bin}/lexicon version")
  end
end
