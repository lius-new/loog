{ config, lib, pkgs, ... }:

with lib;
let
  cfg = config.services.fixtureObserver;
  defaultHost = "127.0.0.1";
  format = pkgs.formats.json {};

  instanceOptions = { name, ... }: {
    options = {
      enable = mkEnableOption "observer instance ${name}";
      address = mkOption {
        type = types.str;
        default = defaultHost;
        description = "Local bind address.";
      };
      port = mkOption {
        type = types.port;
        default = 8080;
      };
      labels = mkOption {
        type = types.listOf types.str;
        default = [ "fixture" "observer" ];
      };
      retentionDays = mkOption {
        type = types.ints.positive;
        default = 14;
      };
    };
  };

  enabledInstances = filterAttrs (_: entry: entry.enable) cfg.instances;
  mkSettings = name: instance: {
    inherit name;
    listen = {
      inherit (instance) address port;
    };
    log = rec {
      format = "json";
      level = cfg.logLevel;
      filename = "/var/lib/fixture-observer/${name}/events.log";
    };
    retention = { days = instance.retentionDays; };
    metadata = { labels = instance.labels; unicode = "观察器"; };
  };

  mkService = name: instance:
    let
      settings = format.generate "fixture-observer-${name}.json" (mkSettings name instance);
      serviceName = "fixture-observer-${name}";
    in nameValuePair serviceName {
      description = "Observer ${name}";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" ];
      environment = {
        FIXTURE_PROFILE = name;
        RUST_LOG = cfg.logLevel;
      };
      serviceConfig = {
        StateDirectory = "fixture-observer/${name}";
        DynamicUser = true;
        Restart = "on-failure";
        ExecStart = "${cfg.package}/bin/fixture-observer --config ${settings}";
        NoNewPrivileges = true;
      };
    };

  activePorts = mapAttrsToList (_: value: value.port) enabledInstances;
in
{
  options.services.fixtureObserver = {
    enable = mkEnableOption "fixture observation service";
    package = mkOption {
      type = types.package;
      default = pkgs.hello;
      description = "Local observer executable package.";
    };
    logLevel = mkOption {
      type = types.enum [ "trace" "debug" "info" "warn" "error" ];
      default = "info";
    };
    instances = mkOption {
      type = types.attrsOf (types.submodule instanceOptions);
      default = {};
      example = {
        north = { enable = true; address = "127.0.0.1"; port = 8081; };
        south = { enable = true; port = 8082; labels = [ "south" ]; };
      };
    };
  };

  config = mkIf cfg.enable {
    assertions = [{
      assertion = length activePorts == length (unique activePorts);
      message = "Enabled observer instances must have distinct ports.";
    }];
    systemd.services = listToAttrs (mapAttrsToList mkService enabledInstances);
    environment.etc."fixture-observer/README".text = ''
      Fixture Observer Configuration
      Instances: ${concatStringsSep ", " (attrNames enabledInstances)}
      Logging: ${cfg.logLevel}
    '';
  };
}
