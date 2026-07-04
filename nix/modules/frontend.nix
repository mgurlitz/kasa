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
      # NOTE: set this via extraBuildArgs (final buildPackage only), NOT
      # crane.args. crane.args feeds buildDepsOnly, so putting the frontend
      # store path there makes every frontend change bust the dependency cache
      # and rebuild all crates. extraBuildArgs only reaches the final crate.
      rust-project.crates."kasa".crane.extraBuildArgs = {
        KASA_FRONTEND_DIST = "${frontend}";
      };
    };
}
