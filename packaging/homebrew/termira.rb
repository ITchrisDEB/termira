# Homebrew formula for termira (Linux and macOS). Prepared, NOT run: the formula has not been tried with brew
# (this formula only builds the Rust crate; the macOS app bundle is built by packaging/macos/build.sh).
# To publish, copy it into a tap repository (Formula/termira.rb); `sha256` must be filled once the tag archive exists:
#   curl -sL <url> | sha256sum
class Termira < Formula
  desc "Tiling terminal emulator written in Rust"
  homepage "https://github.com/ITchrisDEB/termira"
  url "https://github.com/ITchrisDEB/termira/archive/v1.6.3.tar.gz"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000" # TODO: real digest of the tag archive
  license "MIT"
  head "https://github.com/ITchrisDEB/termira.git", branch: "main"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args(path: "crates/termira")
    man1.install Dir["man/*.1"]
    man5.install Dir["man/*.5"]
    bash_completion.install "completions/termira.bash" => "termira"
    zsh_completion.install "completions/termira.zsh" => "_termira"
    fish_completion.install "completions/termira.fish" => "termira.fish"
    # terminfo entry compiled into the keg (tic ships with macOS and ncurses on Linux)
    (share/"terminfo").mkpath
    system "tic", "-x", "-o", share/"terminfo", "crates/termira-shell/scripts/termira.ti"
    if OS.linux?
      share.install "data/termira.desktop" => "applications/termira.desktop"
      Dir["data/icons/termira-*.png"].each do |f|
        n = File.basename(f, ".png").delete_prefix("termira-")
        (share/"icons/hicolor/#{n}x#{n}/apps").install f => "termira.png"
      end
      (share/"icons/hicolor/scalable/apps").install "data/icons/termira.svg"
    end
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/termira --version")
  end
end
