#!/usr/bin/env python3
"""sant_news: every new post in your feeds becomes its own small book (.epub) on the files card.

The feeds live in one file at the card's root, feeds.opml: the standard list any RSS reader can
export. Each <outline> with an xmlUrl is a feed; its text is the publication's name.

Each post is read like a browser's reading mode: the story's text, its pictures and their captions,
nothing else (no scripts, ads, share buttons or trackers). It is saved under Daniel's naming rules,
so it lands on its day in Sant OS's calendar:

  2026.12.09.17.02 - Eric Stone - (Alaska Public Media) - Judge dismisses state official’s defamation lawsuit against Alaska Landmine.epub

  YYYY.MM.DD.HH.MM   when it was published, in the handheld's time zone
  Author             the writers, joined by ", " (left out when the post names none)
  (Publication)      the feed's name in feeds.opml
  Title              the headline; a colon becomes " - " (as sant_inbox's naming.py)

The book carries proper metadata: title, authors, publisher, publication date, language, the
article's address, its summary, section and tags, and for each author their page and picture
when the site gives them (for the people view to come).

Posts already saved are remembered in <card>/.sant_os/news_seen; nothing on the card is ever
overwritten (a clash gets " (2)"). The log is <card>/.sant_os/sant_news.log.

usage: sant_news [--card DIR] [--days N] [--max N] [--url ARTICLE_URL --feed NAME]
"""
import argparse
import datetime as dt
import email.utils
import html as htmlmod
import io
import json
import os
import re
import sys
import time
import uuid
import zipfile
from urllib.parse import urljoin

import feedparser
import requests
from lxml import etree, html as lh
from PIL import Image
from readability import Document

UA = 'Mozilla/5.0 (X11; Linux aarch64) sant_news/1'
TIMEOUT = 30
IMG_MAX = (640, 960)          # the screen is 640 x 480; tall pictures can scroll
IMG_PER_POST = 20
SEEN_KEEP = 50000
NAME_MAX = 240                # bytes; FAT allows 255

DROP = ['script', 'style', 'noscript', 'iframe', 'object', 'embed', 'form', 'input', 'button', 'select',
        'textarea', 'nav', 'aside', 'footer', 'header', 'svg', 'canvas', 'video', 'audio', 'link', 'meta']
KEEP_ATTR = {'a': ['href'], 'img': ['src', 'alt'], 'td': ['colspan', 'rowspan'], 'th': ['colspan', 'rowspan']}
TAGS_OK = {'p', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'blockquote', 'ul', 'ol', 'li', 'figure', 'figcaption',
           'img', 'a', 'em', 'i', 'strong', 'b', 'br', 'hr', 'pre', 'code', 'table', 'thead', 'tbody', 'tr',
           'td', 'th', 'sub', 'sup', 'cite', 'q', 'small', 'dl', 'dt', 'dd', 'div'}
SHARE_WORDS = {'twitter', 'facebook', 'linkedin', 'email', 'bluesky', 'share', 'print', 'reddit', 'whatsapp',
               'copy', 'link', 'x', 'threads', 'mastodon', 'pinterest'}


# ---------------------------------------------------------------- small helpers
def log(card, msg):
    line = '%s %s' % (dt.datetime.now().strftime('%Y-%m-%d %H:%M:%S'), msg)
    print(line, flush=True)
    try:
        with open(os.path.join(card, '.sant_os', 'sant_news.log'), 'a', encoding='utf-8') as f:
            f.write(line + '\n')
    except OSError:
        pass


def safe(s):
    """Drop what macOS and the FAT card refuse in a name (as naming.py). Apostrophes stay."""
    s = re.sub(r'[/\\:*?"<>|\x00-\x1f]', '', s or '')
    return re.sub(r'\s+', ' ', s).strip()


def title_text(t):
    """A colon becomes ' - ', except in a verse reference, where it becomes a dot (Mark 1-8:26)."""
    t = re.sub(r'(\d):(\d)', r'\1.\2', t or '')
    return safe(re.sub(r'\s*:\s*', ' - ', t))


def clean_text(s):
    return re.sub(r'\s+', ' ', htmlmod.unescape(s or '')).strip()


def get(session, url):
    r = session.get(url, timeout=TIMEOUT, headers={'User-Agent': UA})
    r.raise_for_status()
    return r


def parse_time(s):
    """An ISO or RFC 822 time as an aware UTC datetime. A time with no zone is taken as UTC."""
    if not s or not isinstance(s, str):
        return None
    s = s.strip()
    try:
        t = dt.datetime.fromisoformat(s.replace('Z', '+00:00'))
    except ValueError:
        try:
            t = email.utils.parsedate_to_datetime(s)
        except (TypeError, ValueError):
            return None
    return t.replace(tzinfo=dt.timezone.utc) if t.tzinfo is None else t.astimezone(dt.timezone.utc)


# ---------------------------------------------------------------- reading the page
def json_ld(doc):
    """The page's schema.org Article, if it has one."""
    for s in doc.xpath('//script[@type="application/ld+json"]'):
        try:
            data = json.loads(s.text_content())
        except ValueError:
            continue
        stack = [data]
        while stack:
            d = stack.pop(0)
            if isinstance(d, list):
                stack.extend(d)
            elif isinstance(d, dict):
                ty = d.get('@type')
                ty = ty if isinstance(ty, list) else [ty]
                if any(isinstance(t, str) and (t.endswith('Article') or t == 'BlogPosting') for t in ty):
                    return d
                if isinstance(d.get('@graph'), list):
                    stack.extend(d['@graph'])
    return {}


def metas(doc):
    m = {}
    for e in doc.xpath('//meta[@content]'):
        k = (e.get('property') or e.get('name') or '').strip().lower()
        if k:
            m.setdefault(k, []).append(e.get('content').strip())
    return m


def people(ld, entry, m):
    """[{'name', 'url'}] from the page's Article, else the feed, else the author meta tag."""
    out = []
    a = ld.get('author')
    for p in (a if isinstance(a, list) else [a] if a else []):
        if isinstance(p, dict) and p.get('name'):
            out.append({'name': clean_text(p['name']), 'url': p.get('url') or ''})
        elif isinstance(p, str) and not p.startswith('http'):
            out.append({'name': clean_text(p), 'url': ''})
    if not out:
        for p in entry.get('authors') or []:
            if p.get('name'):
                out.append({'name': clean_text(p['name']), 'url': p.get('href') or ''})
    if not out:
        for p in m.get('author', []) + m.get('parsely-author', []):
            if p and not p.startswith('http'):
                out.append({'name': clean_text(p), 'url': ''})
    split = []                              # "By Jane Doe and John Roe" -> two people
    for p in out:
        for n in re.split(r'\s*(?:,|\band\b|&)\s*', re.sub(r'^by\s+', '', p['name'], flags=re.I)):
            if n:
                split.append({'name': n, 'url': p['url']})
    seen, uniq = set(), []
    for p in split:
        if p['name'].lower() not in seen:
            seen.add(p['name'].lower()); uniq.append(p)
    return uniq


def best_src(img):
    """The picture's real address: lazy-loading sites keep it in data-* or srcset."""
    for k in ('data-src', 'data-lazy-src', 'data-original', 'src'):
        v = img.get(k)
        if v and not v.startswith('data:'):
            return v
    cands = [img.get('srcset'), img.get('data-srcset')]
    par = img.getparent()
    if par is not None and par.tag == 'picture':
        cands += [s.get('srcset') for s in par.xpath('source')]
    for v in cands:
        if v:
            return v.split(',')[-1].strip().split(' ')[0]
    return None


def author_photos(doc, base, authors):
    """An author's picture: an <img> inside a link to their page (the byline box most sites have)."""
    for p in authors:
        if not p['url']:
            continue
        want = urljoin(base, p['url']).rstrip('/')
        for a in doc.xpath('//a[@href]'):
            if urljoin(base, a.get('href')).rstrip('/') == want:
                img = a.xpath('.//img')
                src = img and best_src(img[0])
                if src:
                    p['photo'] = urljoin(base, src); break


def lead_figure(doc, body_srcs, base, m):
    """The story's top picture, which reading-mode extractors often drop: the first <figure> in the
    <article> (or <main>), else the og:image with its alt text as the caption."""
    for root in doc.xpath('//article') + doc.xpath('//main'):
        for fig in root.xpath('.//figure'):
            img = fig.xpath('.//img')
            src = img and best_src(img[0])
            if not src:
                continue
            if urljoin(base, src) in body_srcs:
                return None
            cap = ' '.join(clean_text(c.text_content()) for c in fig.xpath('.//figcaption'))
            credit = ' / '.join(t for t in (clean_text(c.text_content()) for c in fig.xpath(
                './/*[contains(translate(@class,"CREDITSOU","creditsou"),"credit") or '
                'contains(translate(@class,"CREDITSOU","creditsou"),"source")]')) if t and t != '/')
            return urljoin(base, src), cap or clean_text(img[0].get('alt')), credit
    if m.get('og:image'):
        src = urljoin(base, m['og:image'][0])
        if src not in body_srcs:
            return src, (m.get('og:image:alt') or [''])[0], ''
    return None


def tidy(frag, base):
    """Reading mode: keep the text, links, pictures and captions; drop everything else."""
    for bad in frag.xpath('|'.join('.//' + t for t in DROP)):
        bad.drop_tree()
    for img in frag.xpath('.//img'):
        src = best_src(img)
        for k in list(img.attrib):
            if k != 'alt':
                del img.attrib[k]
        if src:
            img.set('src', urljoin(base, src))
    for pic in frag.xpath('.//picture'):
        for s in pic.xpath('.//source'):
            s.drop_tree()
        pic.drop_tag()
    for ul in frag.xpath('.//ul|.//ol'):    # share bars: lists of nothing but share links
        words = set(re.findall(r'[a-z]+', clean_text(ul.text_content()).lower()))
        if words and words <= SHARE_WORDS:
            ul.drop_tree()
    for e in list(frag.iter()):
        if not isinstance(e.tag, str):      # comments
            e.drop_tree() if e.getparent() is not None else None
            continue
        if e is not frag and e.tag not in TAGS_OK:
            e.drop_tag()
            continue
        if e.tag != 'img':
            for k in list(e.attrib):
                if k not in KEEP_ATTR.get(e.tag, []):
                    del e.attrib[k]
        if e.tag == 'a' and e.get('href'):
            e.set('href', urljoin(base, e.get('href')))
    for p in frag.xpath('.//p|.//div'):     # empty paragraphs
        if not clean_text(p.text_content()) and not p.xpath('.//img'):
            p.drop_tree()
    return frag


def read_post(session, url, entry):
    page = get(session, url)
    raw, base = page.content, page.url
    doc = lh.fromstring(raw, base_url=base)
    ld, m = json_ld(doc), metas(doc)
    body = tidy(lh.fragment_fromstring(Document(raw, url=base).summary(html_partial=True), create_parent='div'), base)
    lead = lead_figure(doc, {i.get('src') for i in body.xpath('.//img') if i.get('src')}, base, m)
    authors = people(ld, entry, m)
    author_photos(doc, base, authors)
    when = entry.get('published_parsed') or entry.get('updated_parsed')
    # the feed's time first: it carries its zone. Then the page's (some sites mislabel JSON-LD times).
    published = ((when and dt.datetime(*when[:6], tzinfo=dt.timezone.utc))
                 or parse_time((m.get('article:published_time') or [None])[0])
                 or parse_time(ld.get('datePublished')) or dt.datetime.now(dt.timezone.utc))
    title = clean_text(entry.get('title') or ld.get('headline') or (m.get('og:title') or [''])[0]
                       or doc.findtext('.//title') or url)
    lang = doc.get('lang') or (ld.get('inLanguage') if isinstance(ld.get('inLanguage'), str) else '') or 'en'
    tags = []
    for k in ('article:section', 'article:tag'):
        tags += [t for t in m.get(k, []) if t not in tags]
    return {
        'url': base, 'title': title, 'authors': authors, 'published': published,
        'lang': lang.split('-')[0].lower(), 'site': clean_text((m.get('og:site_name') or [''])[0]),
        'description': clean_text((m.get('og:description') or m.get('description') or [''])[0]
                                  or lh.fromstring('<p>%s</p>' % (entry.get('summary') or ' ')).text_content()[:500]),
        'tags': tags, 'body': body, 'lead': lead,
    }


# ---------------------------------------------------------------- the book
def fetch_image(session, src):
    try:
        im = Image.open(io.BytesIO(get(session, src).content))
        im.load()
        if im.mode not in ('RGB', 'L'):
            rgba = im.convert('RGBA')
            im = Image.new('RGB', im.size, (255, 255, 255))
            im.paste(rgba, mask=rgba.split()[-1])
        im.thumbnail(IMG_MAX)
        out = io.BytesIO()
        im.convert('RGB').save(out, 'JPEG', quality=80, optimize=True)
        return out.getvalue()
    except Exception:          # a picture that will not come is left out; its caption stays
        return None


def x(s):
    return htmlmod.escape(s or '', quote=True)


def make_epub(path, post, publication, session, local):
    images = {}                # address -> (name in the book, bytes)

    def take(src):
        if src not in images:
            if len(images) >= IMG_PER_POST:
                return None
            data = fetch_image(session, src)
            if not data:
                return None
            images[src] = ('images/%02d.jpg' % (len(images) + 1), data)
        return images[src][0]

    lead_html = ''
    if post['lead']:
        src, cap, credit = post['lead']
        name = take(src)
        if name or cap:
            lead_html = '<figure>%s%s</figure>' % (
                '<img src="%s" alt="%s"/>' % (name, x(cap)) if name else '',
                '<figcaption>%s%s</figcaption>' % (x(cap), (' <small>(%s)</small>' % x(credit)) if credit else '')
                if cap or credit else '')
    body = post['body']
    for img in body.xpath('.//img'):
        name = img.get('src') and take(img.get('src'))
        if name:
            img.set('src', name); img.set('alt', img.get('alt') or '')
        else:
            img.drop_tree()
    inner = etree.tostring(body, method='xml', encoding='unicode')
    inner = re.sub(r'^<div>|</div>$', '', inner)
    names = [p['name'] for p in post['authors']]
    byline = ' · '.join(filter(None, [('By ' + ', '.join(names)) if names else '', publication,
                                      local.strftime('%-d %B %Y, %-I:%M %p')]))
    xhtml = ('<?xml version="1.0" encoding="utf-8"?>\n<!DOCTYPE html>\n'
             '<html xmlns="http://www.w3.org/1999/xhtml" lang="%s" xml:lang="%s">'
             '<head><meta charset="utf-8"/><title>%s</title><link rel="stylesheet" href="style.css"/></head><body>'
             '<h1>%s</h1><p class="byline">%s</p>%s%s<hr/><p class="source">%s<br/>%s</p></body></html>') % (
        x(post['lang']), x(post['lang']), x(post['title']), x(post['title']), x(byline), lead_html, inner,
        x(publication), x(post['url']))
    uid = 'urn:uuid:%s' % uuid.uuid5(uuid.NAMESPACE_URL, post['url'])
    meta = ['<dc:identifier id="uid">%s</dc:identifier>' % uid,
            '<dc:title>%s</dc:title>' % x(post['title']),
            '<dc:language>%s</dc:language>' % x(post['lang']),
            '<dc:date>%s</dc:date>' % post['published'].strftime('%Y-%m-%dT%H:%M:%SZ'),
            '<dc:publisher>%s</dc:publisher>' % x(publication),
            '<dc:source>%s</dc:source>' % x(post['url']),
            '<meta property="dcterms:modified">%s</meta>' % dt.datetime.now(dt.timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ')]
    if post['description']:
        meta.append('<dc:description>%s</dc:description>' % x(post['description']))
    meta += ['<dc:subject>%s</dc:subject>' % x(t) for t in post['tags']]
    photos = {}
    for i, p in enumerate(post['authors'], 1):
        meta.append('<dc:creator id="author%d">%s</dc:creator>' % (i, x(p['name'])))
        meta.append('<meta refines="#author%d" property="role" scheme="marc:relators">aut</meta>' % i)
        first, _, last = p['name'].rpartition(' ')
        if first:
            meta.append('<meta refines="#author%d" property="file-as">%s, %s</meta>' % (i, x(last), x(first)))
        if p.get('url'):
            meta.append('<meta refines="#author%d" property="sant_os:page">%s</meta>' % (i, x(p['url'])))
        data = p.get('photo') and fetch_image(session, p['photo'])
        if data:                            # their picture rides along in the book, for the people view
            photos['images/author%d.jpg' % i] = data
            meta.append('<meta refines="#author%d" property="sant_os:photo">images/author%d.jpg</meta>' % (i, i))
    manifest = ['<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>',
                '<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>',
                '<item id="css" href="style.css" media-type="text/css"/>',
                '<item id="text" href="article.xhtml" media-type="application/xhtml+xml"/>']
    for n, (name, _) in enumerate(images.values(), 1):
        manifest.append('<item id="img%d" href="%s" media-type="image/jpeg"%s/>' % (
            n, name, ' properties="cover-image"' if n == 1 else ''))
    for n, name in enumerate(photos, 1):
        manifest.append('<item id="author_photo%d" href="%s" media-type="image/jpeg"/>' % (n, name))
    if images:
        meta.append('<meta name="cover" content="img1"/>')
    opf = ('<?xml version="1.0" encoding="utf-8"?>\n'
           '<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid" '
           'prefix="sant_os: https://github.com/daniel-floriano/sant-os_sp#">'
           '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">%s</metadata><manifest>%s</manifest>'
           '<spine toc="ncx"><itemref idref="text"/></spine></package>') % (''.join(meta), ''.join(manifest))
    nav = ('<?xml version="1.0" encoding="utf-8"?>\n<!DOCTYPE html>\n<html xmlns="http://www.w3.org/1999/xhtml" '
           'xmlns:epub="http://www.idpf.org/2007/ops"><head><title>%s</title></head><body><nav epub:type="toc">'
           '<ol><li><a href="article.xhtml">%s</a></li></ol></nav></body></html>') % (x(post['title']), x(post['title']))
    ncx = ('<?xml version="1.0" encoding="utf-8"?>\n<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">'
           '<head><meta name="dtb:uid" content="%s"/></head><docTitle><text>%s</text></docTitle><navMap>'
           '<navPoint id="p1" playOrder="1"><navLabel><text>%s</text></navLabel><content src="article.xhtml"/>'
           '</navPoint></navMap></ncx>') % (uid, x(post['title']), x(post['title']))
    css = ('body{margin:0 1em;line-height:1.4}h1{font-size:1.4em}p.byline,p.source,figcaption{font-size:.85em}'
           'img{max-width:100%;height:auto}figure{margin:1em 0}')
    container = ('<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
                 '<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>'
                 '</rootfiles></container>')
    tmp = os.path.join(os.path.dirname(path), '.sant_os', 'news.part')
    with zipfile.ZipFile(tmp, 'w') as z:
        z.writestr(zipfile.ZipInfo('mimetype'), 'application/epub+zip', compress_type=zipfile.ZIP_STORED)
        z.writestr('META-INF/container.xml', container, compress_type=zipfile.ZIP_DEFLATED)
        for n, s in (('content.opf', opf), ('nav.xhtml', nav), ('toc.ncx', ncx), ('style.css', css),
                     ('article.xhtml', xhtml)):
            z.writestr('OEBPS/' + n, s, compress_type=zipfile.ZIP_DEFLATED)
        for name, data in list(images.values()) + list(photos.items()):
            z.writestr('OEBPS/' + name, data, compress_type=zipfile.ZIP_STORED)
    os.replace(tmp, path)       # never a half-written book on the card


def file_name(card, post, publication, local):
    who = safe(', '.join(p['name'] for p in post['authors']))
    parts = [local.strftime('%Y.%m.%d.%H.%M')] + ([who] if who else []) + (['(%s)' % safe(publication)] if publication else [])
    head = ' - '.join(parts) + ' - '
    title = title_text(post['title'])
    room = NAME_MAX - len(head.encode()) - len(' (99).epub')
    while len(title.encode()) > room:
        title = title[:-1]
    stem = head + title.rstrip(' .-')
    p, n = os.path.join(card, stem + '.epub'), 2
    while os.path.exists(p):
        p = os.path.join(card, '%s (%d).epub' % (stem, n)); n += 1
    return p


# ---------------------------------------------------------------- the sync
def read_opml(path):
    return [((o.get('text') or o.get('title') or '').strip(), o.get('xmlUrl').strip())
            for o in etree.parse(path).getroot().iter('outline') if o.get('xmlUrl')]


def save_post(card, session, url, entry, publication):
    post = read_post(session, url, entry)
    publication = publication or post['site']
    local = post['published'].astimezone()          # the handheld's time zone
    path = file_name(card, post, publication, local)
    make_epub(path, post, publication, session, local)
    os.utime(path, (time.time(), post['published'].timestamp()))
    return path


def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--card', default=os.environ.get('SANT_HOME') or os.environ.get('SANT_ROOT') or '.')
    ap.add_argument('--days', type=float, default=3, help='posts up to this old (default 3)')
    ap.add_argument('--max', type=int, default=30, help='new posts per feed per sync (default 30)')
    ap.add_argument('--url', help='save this one article now, feed or not')
    ap.add_argument('--feed', default='', help='with --url: the publication name')
    a = ap.parse_args()
    card = os.path.abspath(a.card)
    os.makedirs(os.path.join(card, '.sant_os'), exist_ok=True)
    session = requests.Session()
    if a.url:
        log(card, 'saved %s' % os.path.basename(save_post(card, session, a.url, {}, a.feed)))
        return 0
    opml = os.path.join(card, 'feeds.opml')
    if not os.path.exists(opml):
        print('No feeds yet: put feeds.opml at the root of the files card.', file=sys.stderr)
        return 2
    seen_path = os.path.join(card, '.sant_os', 'news_seen')
    seen = [l for l in open(seen_path, encoding='utf-8').read().split('\n') if l] if os.path.exists(seen_path) else []
    seen_set = set(seen)
    cutoff = dt.datetime.now(dt.timezone.utc) - dt.timedelta(days=a.days)
    saved = failed = 0
    for name, feed_url in read_opml(opml):
        try:
            f = feedparser.parse(get(session, feed_url).content)
        except Exception as e:
            log(card, '%s: feed not read (%s)' % (name or feed_url, e)); failed += 1
            continue
        name = name or clean_text(f.feed.get('title', ''))
        n = 0
        for entry in f.entries:
            url, key = entry.get('link'), entry.get('id') or entry.get('link')
            if not url or key in seen_set or n >= a.max:
                continue
            when = entry.get('published_parsed') or entry.get('updated_parsed')
            if when and dt.datetime(*when[:6], tzinfo=dt.timezone.utc) < cutoff:
                continue
            try:
                path = save_post(card, session, url, entry, name)
            except Exception as e:
                log(card, '%s: not saved (%s)' % (url, e)); failed += 1
                continue
            log(card, 'saved %s' % os.path.basename(path)); saved += 1; n += 1
            seen.append(key); seen_set.add(key)
            with open(seen_path + '.new', 'w', encoding='utf-8') as s:
                s.write('\n'.join(seen[-SEEN_KEEP:]) + '\n')
            os.replace(seen_path + '.new', seen_path)
    log(card, 'sync done: %d new, %d failed' % (saved, failed))
    return 0


if __name__ == '__main__':
    sys.exit(main())
