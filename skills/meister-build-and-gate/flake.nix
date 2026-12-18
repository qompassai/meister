# meister-build-and-gate: the programs this skill names, pinned. The comment after each package is the line that names it.
#
# Named by the skill but not supplied here:
#   Rust nightly-2026-10-30: the pin has stable 1.98.1 (SKILL.md:34)
#
# Variables the skill reads or sets:
#   RUSTC_WRAPPER (SKILL.md:26)
{
  description = "meister-build-and-gate: the environment this skill runs in";

  # One nixpkgs revision for every estate skill.
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/7a0f122f5090cf4c2ade2a13a0e229d4e19ba71f";

  outputs =
    { nixpkgs, ... }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      shell = pkgs.mkShellNoCC {
        packages = [
          pkgs.bacon # SKILL.md:61
          pkgs.cargo # SKILL.md:28, SKILL.md:42, SKILL.md:43
          pkgs.clippy # SKILL.md:43
          pkgs.coreutils # SKILL.md:32
          pkgs.gcc # SKILL.md:28, SKILL.md:42, SKILL.md:43
          pkgs.just # SKILL.md:48, SKILL.md:72
          pkgs.rust-analyzer # SKILL.md:72
          pkgs.rustc # SKILL.md:28, SKILL.md:42, SKILL.md:43
          pkgs.rustfmt # SKILL.md:42
          pkgs.util-linux # SKILL.md:27
        ];
      };
    in
    {
      devShells.${system}.default = shell;

      # Fails unless every program above resolves.
      checks.${system}.default =
        pkgs.runCommandLocal "meister-build-and-gate-tools" { inherit (shell) nativeBuildInputs; }
          ''
            for tool in bacon cargo cargo-clippy cargo-fmt cc flock just nice rust-analyzer rustc; do command -v "$tool" || exit 1; done
            touch "$out"
          '';
    };
}
