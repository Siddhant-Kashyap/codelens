# Homebrew formula template, for a tap repo `homebrew-tap`:
#   brew install siddhant-kashyap/tap/codelens
# After each release, fill in the version and the sha256 values from
# SHA256SUMS.txt on the GitHub release page.
class Codelens < Formula
  desc "Fast, read-first code viewer for reviewing what AI agents change"
  homepage "https://github.com/Siddhant-Kashyap/codelens"
  version "0.2.0"
  # license "MIT"  # uncomment once the repo has a LICENSE file

  on_macos do
    url "https://github.com/Siddhant-Kashyap/codelens/releases/download/v#{version}/codelens-v#{version}-macos-universal.tar.gz"
    sha256 "REPLACE_WITH_MACOS_SHA256"
  end

  on_linux do
    on_intel do
      url "https://github.com/Siddhant-Kashyap/codelens/releases/download/v#{version}/codelens-v#{version}-linux-x86_64.tar.gz"
      sha256 "REPLACE_WITH_LINUX_X86_64_SHA256"
    end
    on_arm do
      url "https://github.com/Siddhant-Kashyap/codelens/releases/download/v#{version}/codelens-v#{version}-linux-aarch64.tar.gz"
      sha256 "REPLACE_WITH_LINUX_AARCH64_SHA256"
    end
  end

  def install
    bin.install "bin/codelens"
  end

  test do
    assert_match "usage: codelens", shell_output("#{bin}/codelens --help")
  end
end
