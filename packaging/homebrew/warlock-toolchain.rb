class WarlockToolchain < Formula
  desc "Repository intelligence toolchain: Lexicon, Arcana, Pitlord, Scribe, and the Warlock MCP server"
  homepage "https://github.com/Lokee86/warlock-toolchain"
  version "0.7.0"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.0/lexicon-arcana-bundle-0.7.0-darwin-aarch64.zip"
      sha256 "0d01550230dbdd92c2d27a5310430c808510c24c5561901cb6b27aa57fc8235a"
    end
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.0/lexicon-arcana-bundle-0.7.0-darwin-x86_64.zip"
      sha256 "244569dfa3d5e5ea473a74bedd12a59349ebc97b85c1d17524870c92dc9d3e00"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.7.0/lexicon-arcana-bundle-0.7.0-linux-x86_64.zip"
      sha256 "1bcd66b8c2a43f24b3fd4010c455bb499a4d74a16f6e0028d675806a7f5133e9"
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
