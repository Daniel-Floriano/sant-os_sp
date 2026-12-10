# The network switch (sant_os.network.enable): the news sync now; Wi-Fi, the VPN with its kill
# switch, ad blocking and Bluetooth follow (see the "Add networking and an RSS reader" thread).
#
# News: sant_news turns every new post in <card>/feeds.opml into its own .epub at the card's root,
# named "YYYY.MM.DD.HH.MM - Author - (Publication) - Title.epub", so it lands on its day.
{ config, lib, pkgs, ... }:
let
  cfg = config.sant_os;
  sant_news = pkgs.callPackage ../pkgs/sant_news.nix { };
in
lib.mkIf cfg.network.enable {
  environment.systemPackages = [ sant_news ];
}
