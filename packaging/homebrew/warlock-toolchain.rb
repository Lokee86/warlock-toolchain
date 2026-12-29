class WarlockToolchain < Formula
  desc "Repository analysis, review and documentation with Arcana, Pitlord and Scribe"
  homepage "https://github.com/Lokee86/warlock-toolchain"
  version "0.8.0"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.8.0/warlock-bundle-0.8.0-darwin-aarch64.zip"
      sha256 "9be8c19877fb9548a299b79f82c860b99162ecfdacc6f053d1dfdbd34baaa2c1"
    end
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.8.0/warlock-bundle-0.8.0-darwin-x86_64.zip"
      sha256 "efde1d5354774e101f68fd32765e1bbd89735688196ac0f9f095af2bf11a32e6"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Lokee86/warlock-toolchain/releases/download/v0.8.0/warlock-bundle-0.8.0-linux-x86_64.zip"
      sha256 "4caa1c1d5ff24dba7737c219230b5e6756549e4b05d17969ef32f4de10ec99db"
    end
  end

  def install
    libexec.install "bin", "adapters"
    (bin/"arcana").write_env_script libexec/"bin/arcana", {}
    (bin/"pitlord").write_env_script libexec/"bin/pitlord", {}
    (bin/"scribe").write_env_script libexec/"bin/scribe", {}
    (bin/"warlock-mcp").write_env_script libexec/"bin/warlock-mcp", {}
    man1.install Dir["share/man/man1/*.1"] if File.directory?("share/man/man1")
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/warlock-mcp --version")
    assert_match version.to_s, shell_output("#{bin}/arcana --version")
  end
end
