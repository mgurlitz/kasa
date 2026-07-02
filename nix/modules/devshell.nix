{ inputs, ... }:
{
  perSystem = { config, self', pkgs, lib, ... }:
    let
      node =
        if pkgs ? nodejs_24 then pkgs.nodejs_24
        else if pkgs ? nodejs_22 then pkgs.nodejs_22
        else pkgs.nodejs;
      fontConfig = pkgs.makeFontsConf {
        fontDirectories = with pkgs; [
          dejavu_fonts
          liberation_ttf
          noto-fonts
          noto-fonts-emoji
        ];
      };
    in
    {
    devShells.default = pkgs.mkShell {
      name = "kasa-shell";
      inputsFrom = [
        self'.devShells.rust
        config.pre-commit.devShell # See ./nix/modules/pre-commit.nix
      ];
      packages = with pkgs; [
        just
        node
        chromium
        fontconfig
        dejavu_fonts
        liberation_ttf
        noto-fonts
        noto-fonts-emoji
        nixd # Nix language server
        bacon
        config.process-compose.cargo-doc-live.outputs.package
      ];

      PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD = "1";
      PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH = lib.getExe pkgs.chromium;
      FONTCONFIG_FILE = fontConfig;
    };
  };
}
