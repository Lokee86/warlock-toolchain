class WarlockToolchain < Formula
  desc "Repository intelligence toolchain: Lexicon, Arcana, Pitlord, Scribe, and the Warlock MCP server"
  homepage "https://github.com/Lokee86/warlock-toolchain"
  version "0.6.0"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.6.0/lexicon-arcana-bundle-0.6.0-darwin-aarch64.zip"
      sha256 "94374d2943a2fecb60c049ed08f6dcdfd7df5923497d5f1edc9de2a51c7c2bc8"
    end
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.6.0/lexicon-arcana-bundle-0.6.0-darwin-x86_64.zip"
      sha256 "e89cbbf17c64442dbcd079e19b6694fe2954723dc10f70c0f823af9c732b7f39"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.6.0/lexicon-arcana-bundle-0.6.0-linux-x86_64.zip"
      sha256 "ef8818240f0bd31582816e27f94eba77a35851824a3738579fa9920caa01a7cd"
    end
  end

  def install
    libexec.install "bin", "adapters"
    (bin/"lexicon").write_env_script libexec/"bin/lexicon", {}
    (bin/"arcana").write_env_script libexec/"bin/arcana", {}
    (bin/"pitlord").write_env_script libexec/"bin/pitlord", {}
    (bin/"scribe").write_env_script libexec/"bin/scribe", {}
    (bin/"warlock-mcp").write_env_script libexec/"bin/warlock-mcp", {}
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/warlock-mcp --version")
    assert_match version.to_s, shell_output("#{bin}/lexicon version")
  end
end
