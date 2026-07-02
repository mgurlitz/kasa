{ ... }:
{
  perSystem = { self', pkgs, lib, ... }:
    let
      frontendSrc = lib.cleanSourceWith {
        src = ../../frontend;
        filter = path: type:
          let
            base = baseNameOf path;
            rel = lib.removePrefix (toString ../../frontend + "/") (toString path);
          in
          !(base == "node_modules"
            || base == "dist"
            || base == "test-results"
            || base == "playwright-report"
            || lib.hasPrefix "tests/" rel);
      };

      frontend = pkgs.buildNpmPackage {
        pname = "kasa-frontend";
        version = "0.1.0";
        src = frontendSrc;

        npmDeps = pkgs.importNpmLock { npmRoot = frontendSrc; };
        npmConfigHook = pkgs.importNpmLock.npmConfigHook;
        npmBuildScript = "build";

        installPhase = ''
          runHook preInstall
          cp -r dist $out
          runHook postInstall
        '';
      };
    in
    {
      packages.frontend = frontend;

      # build.rs embeds this dist into the Rust binary: build the Vite app
      # first, then compile the backend with those static assets available.
      rust-project.crates."kasa".crane.args = {
        KASA_FRONTEND_DIST = "${frontend}";
      };
    };
}
