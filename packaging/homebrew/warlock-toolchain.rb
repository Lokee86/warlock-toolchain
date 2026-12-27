class WarlockToolchain < Formula
  desc "Repository intelligence toolchain: Lexicon, Arcana, Pitlord, Scribe, and the Warlock MCP server"
  homepage "https://github.com/Lokee86/warlock-toolchain"
  version "0.7.1"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.1/lexicon-arcana-bundle-0.7.1-darwin-aarch64.zip"
      sha256 "db0d39a6b2f7d4e406ebf64866d54793e4c17ae8dbf12d1ce9d431854670e880"
    end
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.1/lexicon-arcana-bundle-0.7.1-darwin-x86_64.zip"
      sha256 "370d97cd6afac064a077fbeac880033f56ddcdaf57ee9d54a3c8f1f55d2e9bea"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.1/lexicon-arcana-bundle-0.7.1-linux-x86_64.zip"
      sha256 "93cf6725faddf55c361f9141a87795b53fb620c1d2f78f2231b7d2ce98f89e94"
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
