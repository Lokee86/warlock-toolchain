class WarlockToolchain < Formula
  desc "Repository intelligence toolchain: Lexicon, Arcana, Pitlord, Scribe, and the Warlock MCP server"
  homepage "https://github.com/Lokee86/warlock-toolchain"
  version "0.7.2"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.2/lexicon-arcana-bundle-0.7.2-darwin-aarch64.zip"
      sha256 "ba8176c5803e939cfa264b9c16dec798fae8c515a4cc57bc366fce4d3ff7a3e5"
    end
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.2/lexicon-arcana-bundle-0.7.2-darwin-x86_64.zip"
      sha256 "c83b792417872bdccbba866aad8fd8c8c23792c499514e0d17a1cb20f7b493be"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.2/lexicon-arcana-bundle-0.7.2-linux-x86_64.zip"
      sha256 "61417ea3fa67e21d83b19a379f606be9e789138a3dca4f7032978a08863ec9c1"
    end
  end

  def install
    libexec.install "bin", "adapters"
    (bin/"lexicon").write_env_script libexec/"bin/lexicon", {}
    (bin/"arcana").write_env_script libexec/"bin/arcana", {}
    (bin/"pitlord").write_env_script libexec/"bin/pitlord", {}
    (bin/"scribe").write_env_script libexec/"bin/scribe", {}
    (bin/"warlock-mcp").write_env_script libexec/"bin/warlock-mcp", {}
    (bin/"warlock").write_env_script libexec/"bin/warlock", {}
    man1.install Dir["share/man/man1/*.1"] if File.directory?("share/man/man1")
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/warlock-mcp --version")
    assert_match version.to_s, shell_output("#{bin}/lexicon version")
  end
end
