#!/usr/bin/env bash
# Sant OS: a text-first launcher.
#
#   Usage:  bash sant-os-v7.sh [folder]
#           The folder holds your files (.ics .vcf .csv .md .txt .mkv .flac .ffv1).
#           Without an argument it uses $SANT_ROOT, then a folder named "sample" (or
#           "sample-files") next to this script, then ~/sant-files.
#           bash sant-os-v7.sh --contacts [folder]   print the parsed contacts and exit
#           bash sant-os-v7.sh --selftest            check the date math and exit
#           bash sant-os-v7.sh --version
#
#   Day view (main)  Left/Right  slide along People / Places / Things; the selection stays centered
#                    Up/Down     browse the list under the centered item; the list rises
#                                like the PSP/PS3 XMB and the contents show on the right
#                    Enter       open (A)
#                    Delete      go up a level, to the month view
#   Month view       Arrows      move between days (Up/Down = one week)
#                    Enter       open the selected day
#                    Delete      go up (year view is not built yet)
#   q  quit
#
# Works on Bash 3.2 (the macOS default) and newer.
# Fully offline: this script makes no network connections of any kind.
# Weather is read from a local file (first line, e.g. "🌨️ 34°F") and is shown only
# when you are looking at today. If the file is missing, no weather is shown.
# Environment:
#   SANT_ROOT          the folder of files (see Usage)
#   SANT_WEATHER_FILE  path to the weather file
#                      (default: ~/.local/share/sant-os/weather)

SANT_VERSION="0.9.1"
MODE=ui
ROOT_ARG=""
case ${1:-} in
  --version|-v)
    echo "Sant OS $SANT_VERSION (sliding row, block-letter title, month view, XMB-style People list)"
    exit 0 ;;
  --selftest) MODE=selftest ;;
  --contacts) MODE=contacts; ROOT_ARG=${2:-} ;;
  *)          ROOT_ARG=${1:-} ;;
esac

# Box drawing and emoji need UTF-8.
case "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" in
  *[Uu][Tt][Ff]-8*|*[Uu][Tt][Ff]8*) ;;
  *)
    if locale -a 2>/dev/null | grep -qi '^c\.utf'; then export LC_ALL=C.UTF-8
    else export LC_ALL=en_US.UTF-8; fi ;;
esac

TITLE_1='█▄ █ █▀█ █ █ █▀█ █▀'      # "Nouns" in two rows of block letters (shown in the day view)
TITLE_2='█ ▀█ █▄█ █▄█ █ █ ▄█'
TITLE_ROW=4                       # top row of the title, just under the header rule
TITLE_COL=4
ITEMS=(People Places Things)
PEOPLE=0          # which of ITEMS is People
GAP=12            # distance between neighboring items in the row
ITEM=0            # which item is in the center (starts on People)
LSEL=(0 0 0)      # the selected row in each item's list (each remembers its place)
VIEW=day          # day | month
SELDAY=0          # the day being looked at, as days since 1970-01-01
TODAY=0
MSG=""
WEATHER=""
MOON=""
REDRAW=0
FULL=0
W=80 H=24 Y0=7
ESC_WAIT=0.05                      # Bash 3.2 (macOS) only accepts whole seconds
(( BASH_VERSINFO[0] < 4 )) && ESC_WAIT=1

WFILE="${SANT_WEATHER_FILE:-${XDG_DATA_HOME:-$HOME/.local/share}/sant-os/weather}"

MONTHS=(JANUARY FEBRUARY MARCH APRIL MAY JUNE JULY AUGUST SEPTEMBER OCTOBER NOVEMBER DECEMBER)
DAYNAMES=(MONDAY TUESDAY WEDNESDAY THURSDAY FRIDAY SATURDAY SUNDAY)

# ---------- small helpers ----------
at()  { printf '\e[%d;%dH' $(( $1 + 1 )) $(( $2 + 1 )); }              # row col, 0-based
rep() { local s; printf -v s '%*s' "$2" ''; printf '%s' "${s// /$1}"; }  # rep CHAR COUNT

dwidth() {   # display width (emoji count as 2 where wc knows)
  local w
  if w=$(printf '%s' "$1" | wc -L 2>/dev/null) && [[ $w =~ ^[0-9]+$ ]]; then
    printf '%s' "$w"
  else
    printf '%s' "${#1}"
  fi
}

center() {   # center ROW TEXT
  local w; w=$(dwidth "$2")
  at "$1" $(( (W - w) / 2 )); printf '%s' "$2"
}

# ---------- calendar math (pure arithmetic, no date tool needed) ----------
days_from_civil() {   # y m d -> DAYS since 1970-01-01
  local y=$1 m=$2 d=$3 era yoe doy doe mp
  if (( m <= 2 )); then y=$(( y - 1 )); mp=$(( m + 9 )); else mp=$(( m - 3 )); fi
  if (( y >= 0 )); then era=$(( y / 400 )); else era=$(( (y - 399) / 400 )); fi
  yoe=$(( y - era * 400 ))
  doy=$(( (153 * mp + 2) / 5 + d - 1 ))
  doe=$(( yoe * 365 + yoe / 4 - yoe / 100 + doy ))
  DAYS=$(( era * 146097 + doe - 719468 ))
}

civil_from_days() {   # days -> CY CM CD
  local z=$(( $1 + 719468 )) era doe yoe y doy mp
  if (( z >= 0 )); then era=$(( z / 146097 )); else era=$(( (z - 146096) / 146097 )); fi
  doe=$(( z - era * 146097 ))
  yoe=$(( (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365 ))
  y=$(( yoe + era * 400 ))
  doy=$(( doe - (365 * yoe + yoe / 4 - yoe / 100) ))
  mp=$(( (5 * doy + 2) / 153 ))
  CD=$(( doy - (153 * mp + 2) / 5 + 1 ))
  if (( mp < 10 )); then CM=$(( mp + 3 )); else CM=$(( mp - 9 )); fi
  if (( CM <= 2 )); then CY=$(( y + 1 )); else CY=$y; fi
}

month_len() {         # y m -> MLEN
  case $2 in
    1|3|5|7|8|10|12) MLEN=31 ;;
    4|6|9|11) MLEN=30 ;;
    *) if (( ($1 % 4 == 0 && $1 % 100 != 0) || $1 % 400 == 0 )); then MLEN=29; else MLEN=28; fi ;;
  esac
}

weekday_mon0() {      # days -> WD, where Monday=0 ... Sunday=6 (1970-01-01 was a Thursday)
  WD=$(( (($1 + 3) % 7 + 7) % 7 ))
}
# ---------- end calendar math ----------

update_today() {
  local ty tm td
  read -r ty tm td TH TN < <(date '+%Y %m %d %H %M')
  tm=${tm#0}; td=${td#0}                     # "08" would be read as octal
  days_from_civil "$ty" "$tm" "$td"
  TODAY=$DAYS
}

# ---------- moon phase (8 faces, from the synodic month) ----------
moon_face() {
  local ref=947182440 syn=2551443          # new moon 2000-01-06 18:14 UTC
  local i=$(( ( (($1 - ref) % syn) * 8 + syn / 2 ) / syn % 8 ))
  case $i in
    0) MOON=🌑 ;; 1) MOON=🌒 ;; 2) MOON=🌓 ;; 3) MOON=🌔 ;;
    4) MOON=🌕 ;; 5) MOON=🌖 ;; 6) MOON=🌗 ;; *) MOON=🌘 ;;
  esac
}

# ---------- header ----------
draw_header() {
  local line
  update_today
  civil_from_days "$SELDAY"
  printf -v line '%04d.%02d.%02d' "$CY" "$CM" "$CD"
  moon_face $(( SELDAY * 86400 + 43200 ))
  if (( SELDAY == TODAY )); then
    line="$line  $TH:$TN  $MOON"
    WEATHER=""
    [[ -r $WFILE ]] && IFS= read -r WEATHER < "$WFILE"
    WEATHER=${WEATHER//[[:cntrl:]]/}; WEATHER=${WEATHER:0:40}   # plain text only
    [[ -n $WEATHER ]] && line="$line  $WEATHER"
  else
    line="$line  $MOON"
  fi
  at 1 1; printf '%*s' $(( W - 2 )) ''
  center 1 "$line"
}

# ---------- the files: find them, parse them ----------
ROOT_DIR=""; ROOT_ERR=""
F_VCF=(); F_ICS=(); F_CSV=(); F_MD=(); F_TXT=(); F_MKV=(); F_FLAC=(); F_FFV1=()
PN=0; PNAME=(); PSUB=(); PSRC=(); PBLOB=()

resolve_root() {
  local want here cand
  ROOT_DIR=""; ROOT_ERR=""
  want=${ROOT_ARG:-${SANT_ROOT:-}}
  if [[ -n $want ]]; then                      # asked for a folder: use exactly that one
    if [[ -d $want ]]; then ROOT_DIR=$(cd "$want" && pwd); else ROOT_ERR="Folder not found: $want"; fi
    return
  fi
  here=$(cd "$(dirname "${BASH_SOURCE[0]}")" 2>/dev/null && pwd)
  for cand in "$here/sample" "$here/sample-files" "$HOME/sant-files"; do
    if [[ -d $cand ]]; then ROOT_DIR=$(cd "$cand" && pwd); return; fi
  done
}

scan_files() {     # the root of the OS is all files; the UI filters them by type
  F_VCF=(); F_ICS=(); F_CSV=(); F_MD=(); F_TXT=(); F_MKV=(); F_FLAC=(); F_FFV1=()
  [[ -n $ROOT_DIR ]] || return 0
  local f
  while IFS= read -r -d '' f; do
    case $f in
      *.[vV][cC][fF])     F_VCF[${#F_VCF[@]}]=$f ;;
      *.[iI][cC][sS])     F_ICS[${#F_ICS[@]}]=$f ;;
      *.[cC][sS][vV])     F_CSV[${#F_CSV[@]}]=$f ;;
      *.[mM][dD])         F_MD[${#F_MD[@]}]=$f ;;
      *.[tT][xX][tT])     F_TXT[${#F_TXT[@]}]=$f ;;
      *.[mM][kK][vV])     F_MKV[${#F_MKV[@]}]=$f ;;
      *.[fF][lL][aA][cC]) F_FLAC[${#F_FLAC[@]}]=$f ;;
      *.[fF][fF][vV]1)    F_FFV1[${#F_FFV1[@]}]=$f ;;
    esac
  done < <(find "$ROOT_DIR" -type f ! -name '.*' -print0 2>/dev/null)   # ignores ._junk and .DS_Store
}

# vCard parser. Runs in awk (bytes in, bytes out, only ASCII punctuation is interpreted, so UTF-8 passes through
# untouched). Handles vCard 2.1/3.0/4.0, several cards per file, folded lines, CRLF, a BOM, Apple "item1."
# prefixes and TYPE= variants. Output, one field per line, separated by ASCII 31:
#   C <name> <sublabel> <source file>        starts a contact (contacts come out sorted by name)
#   F <kind> <label> <value>                 one field of that contact
IFS= read -r -d '' VCF_AWK <<'AWK_EOF'
BEGIN {
  US = sprintf("%c", 31); RSC = sprintf("%c", 30); BOM = sprintf("%c%c%c", 239, 187, 191)
}
function trim(s) { sub(/^[ \t]+/, "", s); sub(/[ \t]+$/, "", s); return s }
function unesc(s) { gsub(/\\,/, ",", s); gsub(/\\;/, ";", s); gsub(/\\[nN]/, RSC, s); return s }
function label_of(params,   n, i, toks, tk) {
  n = split(params, toks, /[;,=]/)
  for (i = 1; i <= n; i++) {
    tk = toks[i]; gsub(/"/, "", tk)
    if (tk == "cell" || tk == "mobile" || tk == "iphone") return "mobile"
    if (tk == "work" || tk == "home" || tk == "fax" || tk == "pager" || tk == "main" || tk == "other") return tk
  }
  return ""
}
function reset() { fn = ""; nfull = ""; org = ""; title = ""; nick = ""; bday = ""; rev = ""; note = ""; nf = 0 }
function addf(kind, lab, v) { v = trim(v); if (v == "") return; nf++; fk[nf] = kind; fl[nf] = lab; fv[nf] = v }
function dateish(v) {
  if (v ~ /^[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]/) return substr(v, 1, 4) "-" substr(v, 5, 2) "-" substr(v, 7, 2)
  return substr(v, 1, 10)
}
function finish(   nm, sb, blk, i, k, kinds, nk) {
  nm = fn; if (nm == "") nm = nfull; if (nm == "") nm = org
  if (nm == "") for (i = 1; i <= nf; i++) if (fk[i] == "email") { nm = fv[i]; break }
  if (nm == "") nm = "(unnamed)"
  sb = org; if (sb == "") sb = title
  if (sb == "") for (i = 1; i <= nf; i++) if (fk[i] == "email" || fk[i] == "tel") { sb = fv[i]; break }
  blk = ""
  if (org != "")   blk = blk "F" US "org" US US org "\n"
  if (title != "") blk = blk "F" US "title" US US title "\n"
  if (nick != "")  blk = blk "F" US "nick" US US nick "\n"
  nk = split("tel email addr url", kinds, " ")
  for (k = 1; k <= nk; k++) for (i = 1; i <= nf; i++) if (fk[i] == kinds[k]) blk = blk "F" US fk[i] US fl[i] US fv[i] "\n"
  if (bday != "")  blk = blk "F" US "bday" US US bday "\n"
  if (rev != "")   blk = blk "F" US "rev" US US rev "\n"
  if (note != "")  blk = blk "F" US "note" US US note "\n"
  ncards++; cname[ncards] = nm; csub[ncards] = sb; csrc[ncards] = src; cblk[ncards] = blk; ckey[ncards] = tolower(nm)
}
function handle(line,   i, c, inq, colon, left, val, np, parts, name, params, j, lab, na, a, s, nm) {
  inq = 0; colon = 0
  for (i = 1; i <= length(line); i++) {
    c = substr(line, i, 1)
    if (c == "\"") inq = !inq
    else if (c == ":" && !inq) { colon = i; break }
  }
  if (colon == 0) return
  left = substr(line, 1, colon - 1); val = substr(line, colon + 1)
  gsub("[\001-\037\177]", " ", val)
  np = split(left, parts, ";")
  name = toupper(parts[1]); sub(/^[^.]*\./, "", name)
  if (name == "BEGIN") { if (toupper(trim(val)) == "VCARD") { incard = 1; reset() } return }
  if (name == "END")   { if (incard) finish(); incard = 0; return }
  if (!incard) return
  params = ""
  for (j = 2; j <= np; j++) params = params ";" tolower(parts[j])
  lab = label_of(params)
  if (name == "FN") fn = trim(unesc(val))
  else if (name == "N") {
    na = split(val, a, ";"); nm = a[4] " " a[2] " " a[3] " " a[1] " " a[5]
    gsub(/  +/, " ", nm); nfull = trim(unesc(nm))
  }
  else if (name == "ORG") { gsub(/;+/, ", ", val); sub(/, $/, "", val); org = trim(unesc(val)) }
  else if (name == "TITLE") title = trim(unesc(val))
  else if (name == "NICKNAME") nick = trim(unesc(val))
  else if (name == "TEL") { sub(/^[Tt][Ee][Ll]:/, "", val); addf("tel", lab, unesc(val)) }
  else if (name == "EMAIL") addf("email", lab, unesc(val))
  else if (name == "ADR") {
    na = split(val, a, ";"); s = ""
    for (j = 1; j <= 7; j++) if (a[j] != "") s = s (s == "" ? "" : ", ") a[j]
    addf("addr", lab, unesc(s))
  }
  else if (name == "URL") addf("url", "", unesc(val))
  else if (name == "BDAY") bday = dateish(trim(val))
  else if (name == "REV") rev = dateish(trim(val))
  else if (name == "NOTE") note = trim(unesc(val))
}
function flush() { if (have && !skip && cur != "") handle(cur); have = 0; cur = ""; skip = 0 }
function emit(   i, j, t, ord) {
  for (i = 1; i <= ncards; i++) ord[i] = i
  for (i = 2; i <= ncards; i++) {
    t = ord[i]
    for (j = i - 1; j >= 1 && ckey[ord[j]] > ckey[t]; j--) ord[j + 1] = ord[j]
    ord[j + 1] = t
  }
  for (i = 1; i <= ncards; i++) {
    t = ord[i]
    printf "C%s%s%s%s%s%s\n", US, cname[t], US, csub[t], US, csrc[t]
    printf "%s", cblk[t]
  }
}
FNR == 1 { flush(); src = FILENAME; sub(/^.*\//, "", src); incard = 0 }
{
  line = $0
  if (FNR == 1 && substr(line, 1, 3) == BOM) line = substr(line, 4)
  sub(/\r$/, "", line)
  if (have && line ~ /^[ \t]/) { if (!skip) cur = cur substr(line, 2); next }
  flush()
  cur = line; have = 1
  skip = (toupper(substr(line, 1, 16)) ~ /^(ITEM[0-9]+\.)?(PHOTO|LOGO|KEY|SOUND)/)
}
END { flush(); emit() }
AWK_EOF

load_people() {
  PN=0; PNAME=(); PSUB=(); PSRC=(); PBLOB=()
  (( ${#F_VCF[@]} > 0 )) || return 0
  local tag a b c cur=-1
  while IFS=$'\037' read -r tag a b c; do
    case $tag in
      C) cur=$PN; PN=$(( PN + 1 )); PNAME[cur]=$a; PSUB[cur]=$b; PSRC[cur]=$c; PBLOB[cur]="" ;;
      F) PBLOB[cur]="${PBLOB[cur]}${a}"$'\037'"${b}"$'\037'"${c}"$'\n' ;;
    esac
  done < <(LC_ALL=C awk "$VCF_AWK" "${F_VCF[@]}" 2>/dev/null)
}

# ---------- text helpers (all multibyte-safe: no byte cutting) ----------
clip() {   # clip TEXT MAXLEN -> CLIPPED  (ends with an ellipsis when cut)
  local t=$1 m=$2
  if (( ${#t} > m )); then
    (( m < 2 )) && m=2
    CLIPPED="${t:0:$(( m - 1 ))}…"
  else
    CLIPPED=$t
  fi
}

wrap_text() {   # wrap_text TEXT WIDTH -> WRAP[]   (a newline in TEXT starts a new line)
  local text=$1 width=$2 para word line
  (( width < 4 )) && width=4
  WRAP=()
  set -f
  while IFS= read -r para; do
    line=""
    for word in $para; do
      while (( ${#word} > width )); do
        if [[ -n $line ]]; then WRAP[${#WRAP[@]}]=$line; line=""; fi
        WRAP[${#WRAP[@]}]=${word:0:width}
        word=${word:width}
      done
      if [[ -z $line ]]; then line=$word
      elif (( ${#line} + 1 + ${#word} <= width )); then line="$line $word"
      else WRAP[${#WRAP[@]}]=$line; line=$word
      fi
    done
    WRAP[${#WRAP[@]}]=$line
  done <<< "$text"
  set +f
}

# ---------- the detail pane (right-hand side) ----------
LABW=8
PL=(); PI=(); PT=(); PS=()      # label, indent, text, style (b bold, d dim, n normal, r rule)

pane_add() { local n=${#PL[@]}; PL[n]=$1; PI[n]=$2; PT[n]=$3; PS[n]=$4; }

pane_text() {   # pane_text LABEL INDENT TEXT WIDTH STYLE
  local first=1 l
  wrap_text "$3" "$4"
  for l in "${WRAP[@]}"; do
    if (( first )); then pane_add "$1" "$2" "$l" "$5"; first=0; else pane_add "" "$2" "$l" "$5"; fi
  done
}

build_person_pane() {   # build_person_pane INDEX WIDTH
  local i=$1 w=$2 kind lab val txt note=""
  local tw=$(( w - LABW ))
  PL=(); PI=(); PT=(); PS=()
  pane_text "" 0 "${PNAME[i]}" "$w" b
  pane_add "" 0 "" r
  while IFS=$'\037' read -r kind lab val; do
    [[ -z $kind ]] && continue
    if [[ $kind == note ]]; then note=$val; continue; fi
    txt=$val
    [[ -n $lab ]] && txt="$txt ($lab)"
    case $kind in
      nick) kind=aka ;;
      rev)  kind=updated ;;
    esac
    pane_text "$kind" "$LABW" "$txt" "$tw" n
  done <<< "${PBLOB[i]}"
  if [[ -n $note ]]; then
    pane_add "" 0 "" r
    note=${note//$'\036'/$'\n'}
    pane_text "" 0 "$note" "$w" n
  fi
  pane_add "" 0 "" n
  pane_text "file" "$LABW" "${PSRC[i]}" "$tw" d
}

file_summary() {   # one line per supported type, for the placeholder panes
  pane_add "vcf" "$LABW" "${#F_VCF[@]} contact files" d
  pane_add "ics" "$LABW" "${#F_ICS[@]} calendar files" d
  pane_add "csv" "$LABW" "${#F_CSV[@]} tables" d
  pane_add "md" "$LABW" "${#F_MD[@]} notes" d
  pane_add "txt" "$LABW" "${#F_TXT[@]} text files" d
  pane_add "mkv" "$LABW" "${#F_MKV[@]} videos" d
  pane_add "flac" "$LABW" "${#F_FLAC[@]} audio files" d
  pane_add "ffv1" "$LABW" "${#F_FFV1[@]} video files" d
}

build_info_pane() {   # placeholder for the lists that are not built yet
  local w=$1
  PL=(); PI=(); PT=(); PS=()
  pane_text "" 0 "${ITEMS[ITEM]}" "$w" b
  pane_add "" 0 "" r
  pane_text "" 0 "Not built yet." "$w" n
  pane_add "" 0 "" n
  if [[ -n $ROOT_DIR ]]; then
    pane_text "" 0 "Looking in $ROOT_DIR" "$w" d
    pane_add "" 0 "" n
    file_summary
  fi
}

build_empty_people_pane() {
  local w=$1
  PL=(); PI=(); PT=(); PS=()
  pane_text "" 0 "No contacts yet" "$w" b
  pane_add "" 0 "" r
  if [[ -n $ROOT_ERR ]]; then
    pane_text "" 0 "$ROOT_ERR" "$w" n
  elif [[ -z $ROOT_DIR ]]; then
    pane_text "" 0 "No folder found. Make a folder named sample next to this script, or start with: bash ${0##*/} /path/to/folder" "$w" n
  else
    pane_text "" 0 "No .vcf files found in $ROOT_DIR" "$w" n
  fi
}

# ---------- layout of the list and the pane ----------
Y1=10; Ltop=12; Lbot=20; IH=2; SLOTS=4; LX=36; LW=24; PX=63; PW=30; RULE=""
PW_MIN=30; PW_MAX=48

compute_layout() {
  local rows lw
  Y1=$(( Y0 + 3 )); Ltop=$(( Y1 + 2 )); Lbot=$(( H - 4 ))
  rows=$(( Lbot - Ltop + 1 ))
  if (( rows >= 6 )); then IH=2; else IH=1; fi
  SLOTS=$(( rows / IH )); (( SLOTS < 1 )) && SLOTS=1
  for lw in 24 20 16; do                       # the list sits under the centered item
    LW=$lw; LX=$(( W / 2 - 4 ))
    PX=$(( LX + LW + 3 )); PW=$(( W - 3 - PX ))
    (( PW >= PW_MIN )) && break
  done
  if (( PW < PW_MIN )); then                   # narrow screen: slide the list left to make room
    PW=$PW_MIN; PX=$(( W - 3 - PW )); LX=$(( PX - LW - 3 ))
    if (( LX < 3 )); then LX=3; LW=$(( PX - 3 - LX )); fi
  fi
  (( PW > PW_MAX )) && PW=$PW_MAX
  RULE=$(rep '─' "$PW")
}

list_count() { if (( ITEM == PEOPLE )); then LCOUNT=$PN; else LCOUNT=0; fi }

# ---------- day view ----------
draw_items() {
  local y1=$(( Y0 + 3 )) n=${#ITEMS[@]} i text x
  at "$y1" 1; printf '%*s' $(( W - 2 )) ''
  # The row slides: the selected item is always in the middle and the others keep their
  # order on either side. Nothing wraps around.
  for (( i = 0; i < n; i++ )); do
    text=" ${ITEMS[i]} "
    x=$(( W / 2 + (i - ITEM) * GAP - ${#text} / 2 ))
    (( x < 1 || x + ${#text} > W - 1 )) && continue
    at "$y1" "$x"
    if (( i == ITEM )); then printf '\e[7;1m%s\e[27;22m' "$text"; else printf '%s' "$text"; fi
  done
}

draw_pane_lines() {
  local n=${#PL[@]} avail=$(( Lbot - Ltop + 1 )) r y
  for (( r = 0; r < n && r < avail; r++ )); do
    y=$(( Ltop + r ))
    at "$y" "$PX"
    if (( n > avail && r == avail - 1 )); then
      printf '\e[2m… %d more lines\e[22m' $(( n - r ))
      break
    fi
    if [[ -n ${PL[r]} ]]; then printf '\e[2m%-7s\e[22m ' "${PL[r]}"
    elif (( PI[r] > 0 )); then printf '%*s' "${PI[r]}" ''; fi
    case ${PS[r]} in
      b) printf '\e[1m%s\e[22m' "${PT[r]}" ;;
      d) printf '\e[2m%s\e[22m' "${PT[r]}" ;;
      r) printf '\e[2m%s\e[22m' "$RULE" ;;
      *) printf '%s' "${PT[r]}" ;;
    esac
  done
}

draw_list() {
  local n sel k i y below name
  for (( y = Ltop - 1; y <= H - 3; y++ )); do at "$y" 1; printf '%*s' $(( W - 2 )) ''; done
  for (( y = Ltop; y <= Lbot; y++ )); do at "$y" $(( PX - 2 )); printf '\e[2m│\e[22m'; done
  list_count; n=$LCOUNT; sel=${LSEL[ITEM]}
  if (( ITEM == PEOPLE && n > 0 )); then
    if (( sel >= n )); then sel=$(( n - 1 )); LSEL[ITEM]=$sel; fi
    # The selected row is always the top slot, so the list rises as you press Down.
    for (( k = 0; k < SLOTS && sel + k < n; k++ )); do
      i=$(( sel + k )); y=$(( Ltop + k * IH ))
      clip "${PNAME[i]}" $(( LW - 2 )); name=$CLIPPED
      at "$y" "$LX"
      if (( k == 0 )); then printf '\e[7;1m %s \e[27;22m' "$name"; else printf ' %s' "$name"; fi
      if (( IH == 2 )); then
        clip "${PSUB[i]}" $(( LW - 2 ))
        at $(( y + 1 )) $(( LX + 1 )); printf '\e[2m%s\e[22m' "$CLIPPED"
      fi
    done
    if (( sel > 0 )); then at $(( Ltop - 1 )) "$LX"; printf '\e[2m▲ %d\e[22m' "$sel"; fi
    below=$(( n - sel - SLOTS ))
    if (( below > 0 )); then at $(( Lbot + 1 )) "$LX"; printf '\e[2m▼ %d\e[22m' "$below"; fi
    build_person_pane "$sel" "$PW"
  elif (( ITEM == PEOPLE )); then
    at "$Ltop" "$LX"; printf '\e[2m(no contacts)\e[22m'
    build_empty_people_pane "$PW"
  else
    build_info_pane "$PW"
  fi
  draw_pane_lines
}

draw_day() {
  at "$TITLE_ROW" "$TITLE_COL"; printf '%s' "$TITLE_1"
  at $(( TITLE_ROW + 1 )) "$TITLE_COL"; printf '%s' "$TITLE_2"
  draw_items
  draw_list
}

# ---------- month view ----------
hline() {   # hline ROW LEFT MID RIGHT: one horizontal border of the grid
  local s=$2 k
  for (( k = 0; k < 7; k++ )); do
    s="$s$SEG"
    (( k < 6 )) && s="$s$3"
  done
  at "$1" "$GL"; printf '%s%s' "$s" "$4"
}

draw_month() {
  local y m d off mlen weeks cw ch gw top i j r c idx dnum num pad cell s name
  local x0 x1 y0 y1 yy sel_idx
  update_today
  civil_from_days "$SELDAY"; y=$CY; m=$CM; d=$CD
  days_from_civil "$y" "$m" 1; weekday_mon0 "$DAYS"; off=$WD
  month_len "$y" "$m"; mlen=$MLEN
  weeks=$(( (off + mlen + 6) / 7 ))

  cw=$(( (W - 16) / 7 )); (( cw > 16 )) && cw=16; (( cw < 3 )) && cw=3
  ch=$(( (H - 8) / 6 - 1 )); (( ch < 1 )) && ch=1     # sized for 6 weeks so it never jumps
  gw=$(( 7 * cw + 8 )); GL=$(( (W - gw) / 2 )); (( GL < 1 )) && GL=1
  top=5
  SEG=$(rep '─' "$cw")

  at 3 "$GL"; printf '\e[1m%s %d\e[22m' "${MONTHS[m-1]}" "$y"
  for (( i = 0; i < 7; i++ )); do          # full names if the longest (WEDNESDAY) fits, else MON TUE ...
    name=${DAYNAMES[i]}; (( cw < 10 )) && name=${name:0:3}
    at 4 $(( GL + i * (cw + 1) + 2 )); printf '%s' "$name"
  done

  for (( j = 0; j < weeks; j++ )); do
    if (( j == 0 )); then hline $(( top + j * (ch + 1) )) '┌' '┬' '┐'
    else hline $(( top + j * (ch + 1) )) '├' '┼' '┤'; fi
    for (( r = 0; r < ch; r++ )); do
      s='│'
      for (( c = 0; c < 7; c++ )); do
        idx=$(( j * 7 + c )); dnum=$(( idx - off + 1 ))
        if (( r == 0 && dnum >= 1 && dnum <= mlen )); then
          num=$dnum
          pad=$(( cw - 1 - ${#num} )); (( pad < 0 )) && pad=0
          if (( SELDAY - (d - 1) + (dnum - 1) == TODAY )); then num=$'\e[4m'"$num"$'\e[24m'; fi
          printf -v cell ' %s%*s' "$num" "$pad" ''
        else
          printf -v cell '%*s' "$cw" ''
        fi
        s="${s}${cell}│"
      done
      at $(( top + j * (ch + 1) + 1 + r )) "$GL"; printf '%s' "$s"
    done
  done
  hline $(( top + weeks * (ch + 1) )) '└' '┴' '┘'

  # Heavy border around the selected day.
  sel_idx=$(( off + d - 1 ))
  x0=$(( GL + (sel_idx % 7) * (cw + 1) )); x1=$(( x0 + cw + 1 ))
  y0=$(( top + (sel_idx / 7) * (ch + 1) )); y1=$(( y0 + ch + 1 ))
  at "$y0" "$x0"; printf '┏%s┓' "$(rep '━' "$cw")"
  for (( yy = y0 + 1; yy < y1; yy++ )); do
    at "$yy" "$x0"; printf '┃'; at "$yy" "$x1"; printf '┃'
  done
  at "$y1" "$x0"; printf '┗%s┛' "$(rep '━' "$cw")"
  # keep the selected number bold
  at $(( y0 + 1 )) $(( x0 + 2 )); printf '\e[1m%s\e[22m' "$d"
}

# ---------- frame and screens ----------
draw_msg() {
  at $(( H - 2 )) 3; printf '%*s' $(( W - 6 )) ''
  at $(( H - 2 )) 3
  if [[ -n $MSG ]]; then
    printf '\e[2m%s\e[22m' "$MSG"
  elif [[ $VIEW == day ]]; then
    printf '\e[2m↑↓ browse   ←→ switch   Enter open   Delete up   q quit\e[22m'
  else
    printf '\e[2m←→ day   ↑↓ week   Enter open day   Delete up   q quit\e[22m'
  fi
}

clear_body() {
  local y
  for (( y = 3; y <= H - 3; y++ )); do at "$y" 1; printf '%*s' $(( W - 2 )) ''; done
}

draw_body() {
  if [[ $VIEW == day ]]; then draw_day; else draw_month; fi
}

draw_all() {
  local y
  REDRAW=0; FULL=0
  read -r H W < <(stty size 2>/dev/null) || { H=24; W=80; }
  Y0=$(( H * 3 / 10 )); (( Y0 < 5 )) && Y0=5
  compute_layout
  printf '\e[0m\e[2J'
  at 0 0; printf '┌%s┐' "$(rep '─' $(( W - 2 )))"
  for (( y = 1; y < H - 1; y++ )); do
    at "$y" 0; printf '│'; at "$y" $(( W - 1 )); printf '│'
  done
  at $(( H - 1 )) 0; printf '└%s┘' "$(rep '─' $(( W - 2 )))"
  at $(( H - 1 )) $(( W - 10 )); printf ' v%s ' "$SANT_VERSION"                    # version stamp
  at 2 3; rep '─' $(( W - 6 ))                                    # rule under the header
  draw_header; draw_body; draw_msg
}

# ---------- load the files, then offer the non-UI modes ----------
resolve_root
scan_files
load_people

if [[ $MODE == selftest ]]; then
  update_today; civil_from_days "$TODAY"; weekday_mon0 "$TODAY"
  printf 'date says:        %s\n' "$(date '+%Y-%m-%d')"
  printf 'script computes:  %04d-%02d-%02d\n' "$CY" "$CM" "$CD"
  printf 'weekday (Mon=1):  date says %s, script computes %d\n' "$(date +%u)" $(( WD + 1 ))
  exit 0
fi

if [[ $MODE == contacts ]]; then
  echo "folder: ${ROOT_DIR:-none}${ROOT_ERR:+ ($ROOT_ERR)}"
  echo "files:  vcf ${#F_VCF[@]}, ics ${#F_ICS[@]}, csv ${#F_CSV[@]}, md ${#F_MD[@]}, txt ${#F_TXT[@]}, mkv ${#F_MKV[@]}, flac ${#F_FLAC[@]}, ffv1 ${#F_FFV1[@]}"
  echo "contacts: $PN"
  for (( i = 0; i < PN; i++ )); do
    echo "== ${PNAME[i]} | ${PSUB[i]} | ${PSRC[i]}"
    while IFS=$'\037' read -r k l v; do
      [[ -n $k ]] && echo "   $k | $l | ${v//$'\036'/ / }"
    done <<< "${PBLOB[i]}"
  done
  exit 0
fi

# ---------- terminal setup / teardown ----------
# Keys pressed while the screen is being drawn must not be echoed: on the handheld's console a
# held arrow key used to print "^[[D" over the frame, which looked like a broken border.
SAVED_STTY=$(stty -g 2>/dev/null)
stty -echo -icanon 2>/dev/null
cleanup() { printf '\e[0m\e[?25h\e[?1049l'; [[ -n $SAVED_STTY ]] && stty "$SAVED_STTY" 2>/dev/null; }
trap cleanup EXIT
trap 'REDRAW=1' WINCH
trap 'exit 0' INT TERM

update_today
SELDAY=$TODAY
printf '\e[?1049h\e[?25l'
draw_all

# ---------- main loop ----------
n=${#ITEMS[@]}
while true; do
  key=""; rest=""; act=""
  if IFS= read -rsn1 -t 1 key; then
    MSG=""
    if [[ $key == $'\e' ]]; then
      IFS= read -rsn2 -t "$ESC_WAIT" rest
      case $rest in
        '[C'|'OC') act=right ;;
        '[D'|'OD') act=left ;;
        '[A'|'OA') act=up ;;
        '[B'|'OB') act=down ;;
        '[3') IFS= read -rsn1 -t "$ESC_WAIT" _tilde; act=back ;;   # forward Delete = ESC [ 3 ~
      esac
    else
      case $key in
        l) act=right ;;
        h) act=left ;;
        k) act=up ;;
        j) act=down ;;
        q|Q) exit 0 ;;
        '') act=enter ;;
        $'\x7f'|$'\b') act=back ;;                           # Backspace / Delete
      esac
    fi

    case "$VIEW:$act" in
      day:left)     if (( ITEM > 0 )); then ITEM=$(( ITEM - 1 )); fi ;;
      day:right)    if (( ITEM < n - 1 )); then ITEM=$(( ITEM + 1 )); fi ;;
      day:down)     list_count; if (( LSEL[ITEM] < LCOUNT - 1 )); then LSEL[ITEM]=$(( LSEL[ITEM] + 1 )); fi ;;
      day:up)       if (( LSEL[ITEM] > 0 )); then LSEL[ITEM]=$(( LSEL[ITEM] - 1 )); fi ;;
      day:enter)
        list_count
        if (( LCOUNT > 0 )); then sel=${LSEL[ITEM]}; MSG="${PNAME[sel]}: full view not built yet"
        else MSG="${ITEMS[ITEM]}: not built yet"; fi ;;
      day:back)     VIEW=month; FULL=1 ;;
      month:left)   SELDAY=$(( SELDAY - 1 )) ;;
      month:right)  SELDAY=$(( SELDAY + 1 )) ;;
      month:up)     SELDAY=$(( SELDAY - 7 )) ;;
      month:down)   SELDAY=$(( SELDAY + 7 )) ;;
      month:enter)  VIEW=day; FULL=1 ;;
      month:back)   MSG="Year view: not built yet" ;;
    esac

    if (( REDRAW || FULL )); then
      draw_all
    elif [[ $VIEW == day ]]; then
      draw_header; draw_items; draw_list; draw_msg
    else
      draw_header; clear_body; draw_month; draw_msg
    fi
  else
    (( REDRAW )) && draw_all
    draw_header                                              # keep the clock current
  fi
done
