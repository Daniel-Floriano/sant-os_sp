# sant_news: every new post in the feeds on the files card becomes its own .epub at the card's root,
# named by Daniel's rules (see pkgs/sant_news/sant_news.py). Python with feedparser, readability-lxml
# and Pillow: about 60 MB on the image, only with sant_os.network.enable.
{ python3, runCommand }:
let
  py = python3.withPackages (p: [ p.feedparser p.readability-lxml p.lxml p.lxml-html-clean p.pillow p.requests ]);
in
runCommand "sant_news" { meta.mainProgram = "sant_news"; } ''
  mkdir -p $out/bin
  { echo "#!${py}/bin/python3 -I"; tail -n +2 ${./sant_news/sant_news.py}; } > $out/bin/sant_news
  chmod +x $out/bin/sant_news
''
