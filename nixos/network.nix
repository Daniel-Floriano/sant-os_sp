# The network switch (sant_os.network.enable). Off, the image is offline like firmware (sp.nix).
# On, everything below, built to keep the handheld as closed as it can be while it is online:
#
#   Wi-Fi       iwd, which also does DHCP. The radio is off at boot and comes on only when you
#               turn it on (Menu > Network) or sync the news; sant_wifi is the one tool for it.
#   Kill switch nftables, default deny both ways. Nothing comes in that the handheld did not ask
#               for. Nothing goes out except through the VPN tunnel (wg0); the only traffic allowed
#               beside it is DHCP, the tunnel's own packets to its server, and the clock (NTP to two
#               fixed addresses, which WireGuard needs to be right). With no VPN set up, nothing
#               reaches the internet at all.
#   VPN         WireGuard, from any provider's .conf (Mullvad, Proton, your own server). Put the
#               .conf file at the root of the files card; sant_vpn moves it off the card into
#               /var/lib/sant_os (root only: it holds your private key) and brings the tunnel up.
#               DNS goes to the provider's resolver inside the tunnel.
#   Ad blocking Steven Black's unified hosts list (ads, trackers, malware), built into /etc/hosts.
#   Bluetooth   bluez, powered off at boot; pair from Menu > Network (bluetoothctl underneath).
#   News        sant_news (pkgs/sant_news): every new post in <card>/feeds.opml becomes its own .epub,
#               "YYYY.MM.DD.HH.MM - Author - (Publication) - Title.epub". sant_sync turns Wi-Fi on,
#               waits for the network and the tunnel, runs sant_news and turns Wi-Fi off again.
#
# No server of any kind listens: no SSH, no mDNS, no remote login.
{ config, lib, pkgs, ... }:
let
  cfg = config.sant_os;
  sant_news = pkgs.callPackage ../pkgs/sant_news.nix { };
  ntp = [ "162.159.200.1" "162.159.200.123" ];          # time.cloudflare.com, by address: no DNS before the tunnel
  state = "/var/lib/sant_os";

  # Wi-Fi for Sant OS (runs as player: iwd lets the wheel group in). Plain tab-separated output.
  sant_wifi = pkgs.writeShellApplication {
    name = "sant_wifi";
    runtimeInputs = [ pkgs.iwd pkgs.jq pkgs.systemd pkgs.coreutils ];
    checkPhase = "";
    text = ''
      # usage: sant_wifi on|off|status|scan|list|connect <name> (passphrase on stdin)|forget <name>
      objs() { busctl --system --json=short call net.connman.iwd / org.freedesktop.DBus.ObjectManager GetManagedObjects; }
      path_of() { objs | jq -r --arg i "$1" '.data[0] | to_entries[] | select(.value[$i]) | .key' | head -n1; }
      dev=$(for d in /sys/class/net/*/wireless; do [ -e "$d" ] && basename "$(dirname "$d")"; done | head -n1)
      [ -n "$dev" ] || { echo "error	no Wi-Fi device"; exit 1; }
      devpath=$(path_of net.connman.iwd.Device)
      power() { busctl --system set-property net.connman.iwd "$devpath" net.connman.iwd.Device Powered b "$1"; }
      case "''${1:-status}" in
        on)  power true ;;
        off) power false ;;
        status)
          p=$(busctl --system get-property net.connman.iwd "$devpath" net.connman.iwd.Device Powered | cut -d' ' -f2)
          st=$(path_of net.connman.iwd.Station)
          s=disconnected; n=""
          if [ "$p" = true ] && [ -n "$st" ]; then
            s=$(busctl --system get-property net.connman.iwd "$st" net.connman.iwd.Station State | cut -d'"' -f2)
            if np=$(busctl --system get-property net.connman.iwd "$st" net.connman.iwd.Station ConnectedNetwork 2>/dev/null); then
              n=$(busctl --system get-property net.connman.iwd "$(echo "$np" | cut -d'"' -f2)" net.connman.iwd.Network Name | cut -d'"' -f2)
            fi
          fi
          printf 'power\t%s\nstate\t%s\nnetwork\t%s\nvpn\t%s\n' "$([ "$p" = true ] && echo on || echo off)" "$s" "$n" \
            "$(cat /run/sant_os/vpn_status 2>/dev/null || echo none)" ;;
        scan)
          st=$(path_of net.connman.iwd.Station); [ -n "$st" ] || { echo "error	Wi-Fi is off"; exit 1; }
          busctl --system call net.connman.iwd "$st" net.connman.iwd.Station Scan 2>/dev/null || true ;;
        list)  # name, security, bars 0-4, known 0/1, connected 0/1; strongest first
          st=$(path_of net.connman.iwd.Station); [ -n "$st" ] || exit 0
          cur=$(busctl --system get-property net.connman.iwd "$st" net.connman.iwd.Station ConnectedNetwork 2>/dev/null | cut -d'"' -f2 || true)
          all=$(objs)
          busctl --system --json=short call net.connman.iwd "$st" net.connman.iwd.Station GetOrderedNetworks \
            | jq -r '.data[0][] | "\(.[0])\t\(.[1])"' | while IFS=$'\t' read -r np sig; do
              echo "$all" | jq -r --arg p "$np" --arg s "$sig" --arg c "$cur" '.data[0][$p]["net.connman.iwd.Network"] as $n |
                "\($n.Name.data)\t\($n.Type.data)\t\(if ($s|tonumber) > -6000 then 4 elif ($s|tonumber) > -6700 then 3
                  elif ($s|tonumber) > -7500 then 2 elif ($s|tonumber) > -8500 then 1 else 0 end)\t\(if $n.KnownNetwork then 1 else 0 end)\t\(if $p == $c then 1 else 0 end)"'
            done ;;
        connect)
          name=''${2:?name}; pass=""
          [ -t 0 ] || IFS= read -r pass || true
          if [ -n "$pass" ]; then iwctl --passphrase "$pass" station "$dev" connect "$name"
          else iwctl station "$dev" connect "$name"; fi ;;
        forget) iwctl known-networks "''${2:?name}" forget ;;
        *) echo "usage: sant_wifi on|off|status|scan|list|connect <name>|forget <name>" >&2; exit 2 ;;
      esac
    '';
  };

  # The root side of the VPN: take a .conf off the card, keep it where only root can read it,
  # open the kill switch for its server only, and bring the tunnel up.
  sant_vpn = pkgs.writeShellApplication {
    name = "sant_vpn";
    runtimeInputs = [ pkgs.wireguard-tools pkgs.nftables pkgs.coreutils pkgs.gnugrep pkgs.gnused pkgs.iproute2 pkgs.openresolv pkgs.procps ];
    checkPhase = "";
    text = ''
      conf=${state}/wireguard/wg0.conf
      mkdir -p /run/sant_os ${state}/wireguard; chmod 700 ${state}/wireguard
      status() { echo "$1" > /run/sant_os/vpn_status; echo "sant_vpn: $1"; }
      card_log() { for c in "''${SANT_CARD:-/media/sant_files}" /boot/firmware/sant-files; do
                     [ -d "$c/.sant_os" ] && echo "$(date '+%F %T') $1" >> "$c/.sant_os/network.log" && break; done; }
      # 1. a new .conf at the root of a card: import it (the newest wins), then take it off the card
      for c in "''${SANT_CARD:-/media/sant_files}" /boot/firmware/sant-files; do
        [ -d "$c" ] || continue
        for f in "$c"/*.conf; do
          [ -f "$f" ] && grep -q '^\[Interface\]' "$f" && grep -q '^PrivateKey' "$f" || continue
          install -m 600 "$f" "$conf.new" && mv "$conf.new" "$conf" && rm -f "$f"
          card_log "VPN: imported $(basename "$f") and removed it from the card (it holds your private key)"
        done
      done
      [ -f "$conf" ] || { status none; exit 0; }
      # 2. the kill switch lets the tunnel's own packets reach its server, and nothing else
      ep=$(grep -i '^Endpoint' "$conf" | head -n1 | sed 's/.*=[[:space:]]*//')
      host=''${ep%:*}; host=''${host#[}; host=''${host%]}
      nft flush set inet sant_os vpn4; nft flush set inet sant_os vpn6
      case "$host" in
        *:*) nft add element inet sant_os vpn6 "{ $host }" ;;
        *[a-zA-Z]*) status "error: the VPN file names its server by name ($host); use the provider's file with an IP address"
                    card_log "VPN: $host is a name, not an address: download the file with the server's IP"; exit 1 ;;
        *) nft add element inet sant_os vpn4 "{ $host }" ;;
      esac
      # 3. the tunnel
      wg-quick down "$conf" 2>/dev/null || true
      if wg-quick up "$conf"; then status "up	$host"; else status "error: the tunnel did not start"; exit 1; fi
    '';
  };

  # News, start to finish: Wi-Fi on, wait for the network and the tunnel, sync, Wi-Fi off (if it
  # was off before). Runs as player, from Sant OS (X in the day view) or by hand.
  sant_sync = pkgs.writeShellApplication {
    name = "sant_sync";
    runtimeInputs = [ sant_wifi sant_news pkgs.coreutils pkgs.gnugrep ];
    checkPhase = "";
    text = ''
      was=$(sant_wifi status | grep '^power' | cut -f2)
      [ "$was" = on ] || sant_wifi on
      ok=""
      for _ in $(seq 1 45); do
        s=$(sant_wifi status)
        if echo "$s" | grep -q '^state	connected' && echo "$s" | grep -q '^vpn	up'; then ok=1; break; fi
        sleep 1
      done
      if [ -n "$ok" ]; then sant_news "$@"; else echo "sant_sync: no network through the VPN (check Menu > Network)" >&2; fi
      [ "$was" = on ] || sant_wifi off
      [ -n "$ok" ]
    '';
  };
in
lib.mkIf cfg.network.enable {
  environment.systemPackages = [ sant_news sant_wifi sant_sync pkgs.iwd pkgs.wireguard-tools pkgs.bluez ];

  # ---- Wi-Fi -------------------------------------------------------------------------------
  networking.wireless.iwd = {
    enable = true;
    settings = {
      General.EnableNetworkConfiguration = true;     # iwd's own DHCP: no dhcpcd
      Network.NameResolvingService = "none";         # the network's DNS is never used: DNS goes through the VPN
      Settings.AutoConnect = true;
      General.AddressRandomization = "network";      # a different hardware address on each network
    };
  };
  systemd.services.sant_os-wifi-off = {
    description = "Sant OS: Wi-Fi radio off at boot";
    wantedBy = [ "multi-user.target" ];
    after = [ "iwd.service" "cage-tty1.service" ]; requires = [ "iwd.service" ];
    serviceConfig = { Type = "oneshot"; User = "player"; };
    script = "for _ in $(seq 1 15); do ${sant_wifi}/bin/sant_wifi off && exit 0; sleep 1; done; exit 1";
    path = [ pkgs.coreutils ];
  };

  # ---- kill switch -------------------------------------------------------------------------
  networking.nftables.enable = true;
  networking.nftables.ruleset = ''
    table inet sant_os {
      set vpn4 { type ipv4_addr; }
      set vpn6 { type ipv6_addr; }
      chain input {
        type filter hook input priority filter; policy drop;
        iif lo accept
        ct state established,related accept
        udp sport 67 udp dport 68 accept                                    # DHCP answers
        icmpv6 type { nd-neighbor-solicit, nd-neighbor-advert, nd-router-advert } accept
      }
      chain forward { type filter hook forward priority filter; policy drop; }
      chain output {
        type filter hook output priority filter; policy drop;
        oif lo accept
        oifname "wg0" accept                                                # everything, through the tunnel
        ip daddr @vpn4 meta l4proto udp accept                                       # the tunnel itself
        ip6 daddr @vpn6 meta l4proto udp accept
        udp sport 68 udp dport 67 accept                                    # DHCP
        ip daddr { ${lib.concatStringsSep ", " ntp} } udp dport 123 accept   # the clock
        icmpv6 type { nd-neighbor-solicit, nd-neighbor-advert, nd-router-solicit } accept
      }
    }
  '';
  services.timesyncd.servers = ntp;
  services.timesyncd.fallbackServers = ntp;

  # ---- VPN ---------------------------------------------------------------------------------
  systemd.services.sant_vpn = {
    description = "Sant OS: WireGuard VPN (import a .conf from the card, kill switch, tunnel up)";
    wantedBy = [ "multi-user.target" ];
    after = [ "nftables.service" "boot-firmware.mount" "media-sant_files.mount" "cage-tty1.service" ];
    wants = [ "nftables.service" ];
    serviceConfig = { Type = "oneshot"; RemainAfterExit = true; ExecStart = "${sant_vpn}/bin/sant_vpn"; };
  };
  # Sant OS asks for a fresh look at the card (Menu > Network > VPN) by touching this file.
  systemd.tmpfiles.rules = [ "d /run/sant_os 0775 root users -" "d ${state} 0755 root root -" ];
  systemd.paths.sant_vpn-refresh = {
    wantedBy = [ "multi-user.target" ];
    pathConfig.PathChanged = "/run/sant_os/vpn_request";
  };
  systemd.services.sant_vpn-refresh = {
    description = "Sant OS: look for a new VPN file on the card";
    serviceConfig = { Type = "oneshot"; ExecStart = "${sant_vpn}/bin/sant_vpn"; };
  };
  networking.resolvconf.enable = true;                 # wg-quick hands the provider's DNS to resolvconf

  # ---- ad blocking -------------------------------------------------------------------------
  networking.stevenblack.enable = true;

  # ---- Bluetooth ---------------------------------------------------------------------------
  hardware.bluetooth = { enable = true; powerOnBoot = false; };
  services.dbus.packages = [
    (pkgs.writeTextDir "share/dbus-1/system.d/sant_os-bluetooth.conf" ''
      <!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"
        "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
      <busconfig>
        <policy group="wheel">
          <allow send_destination="org.bluez"/>
          <allow send_interface="org.bluez.Agent1"/>
        </policy>
      </busconfig>
    '')
  ];

  # ---- connections after the screen -------------------------------------------------------
  # Connections load after Sant OS is on the screen: none of them is on the way to it, and on
  # the SD card they would compete with it for the card and the CPU. (Nothing goes out before the
  # kill switch: nftables still starts early, and Wi-Fi is off until asked for.)
  systemd.services.bluetooth.after = [ "cage-tty1.service" ];
  # (Not iwd or the clock: iwd comes before network.target and the clock before sysinit, both of
  # which Sant OS's own start waits on, so ordering them after it would be a loop.)

  # ---- nothing listens ---------------------------------------------------------------------
  services.openssh.enable = lib.mkForce false;
  services.avahi.enable = lib.mkForce false;
}
