class WarlockToolchain < Formula
  desc "Repository intelligence toolchain: Lexicon, Arcana, Pitlord, Scribe, and the Warlock MCP server"
  homepage "https://github.com/Lokee86/warlock-toolchain"
  version "0.7.2"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.2/lexicon-arcana-bundle-0.7.2-darwin-aarch64.zip"
      sha256 "bdcca7385d76de4fa81f44827da5f8f8829fda310e21257b4e31a47a8fedf31d"
    end
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.2/lexicon-arcana-bundle-0.7.2-darwin-x86_64.zip"
      sha256 "fe211e54d5b434e6a64e593050d0716f2936dbb882e4695af440e262baf70ddf"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.2/lexicon-arcana-bundle-0.7.2-linux-x86_64.zip"
      sha256 "309db761aae17fff02bf1c2999ba853707cb2f0026e1635104ccdc11d70e780a"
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
