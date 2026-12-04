# Tsuki の運用ボリュームのバックアップと復元。compose の backup サービスの中で `sh -c "$(cat scripts/backup.sh)" backup <mode>` として動かす。
#   archive stdout   /data のアーカイブを標準出力へ書く
#   archive snapshot /data のアーカイブを /backups に残し、新しい 10 件より古いものを消す。作ったファイル名を出力する
#   check            標準入力のアーカイブを /restore に展開し、目録と照合する
#   apply            照合済みの /restore で /data を置き換える
#   clear            /restore を空にする
# アーカイブには MANIFEST.sha256（全ファイルの SHA-256）と CREATED_AT（作成時刻）を含める。
set -eu
mode=${1:?mode is required}
log() { printf '%s backup: %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*" >&2; }

archive() {
  # 書き込み中のファイルと目録が食い違わないよう、写しを作ってから目録とアーカイブを作る。
  work="/backups/.work-$$"
  rm -rf "$work"
  mkdir -p "$work/data"
  trap 'rm -rf "$work"' EXIT
  cp -a /data/. "$work/data/"
  (cd "$work/data" && find . -type f -print | LC_ALL=C sort | while IFS= read -r file; do sha256sum "$file"; done) > "$work/MANIFEST.sha256"
  date -u +%Y-%m-%dT%H:%M:%SZ > "$work/CREATED_AT"
  log "archiving $(wc -l < "$work/MANIFEST.sha256") files"
  tar -czf - -C "$work/data" . -C "$work" MANIFEST.sha256 CREATED_AT
}

case "$mode" in
  archive)
    target=${2:?archive target is required (stdout or snapshot)}
    if [ "$target" = stdout ]; then
      archive
    elif [ "$target" = snapshot ]; then
      name="tsuki-data-$(date -u +%Y%m%dT%H%M%S%3NZ).tar.gz"
      archive > "/backups/$name.partial"
      mv "/backups/$name.partial" "/backups/$name"
      ls -1 /backups | grep -E '^tsuki-data-[0-9TZ]+\.tar\.gz$' | LC_ALL=C sort -r | tail -n +11 | while IFS= read -r old; do
        rm -- "/backups/$old"
        log "removed old snapshot $old"
      done
      log "saved snapshot $name"
      echo "$name"
    else
      echo "unknown archive target: $target" >&2
      exit 2
    fi
    ;;
  check)
    find /restore -mindepth 1 -delete
    tar -xzf - -C /restore
    for required in MANIFEST.sha256 CREATED_AT; do
      [ -f "/restore/$required" ] || { echo "archive has no $required" >&2; exit 1; }
    done
    (cd /restore && sha256sum --check --quiet --strict MANIFEST.sha256)
    extra=$(cd /restore && find . -type f ! -path ./MANIFEST.sha256 ! -path ./CREATED_AT -print | LC_ALL=C sort | while IFS= read -r file; do
      grep -qxF "$(sha256sum "$file")" MANIFEST.sha256 || echo "$file"
    done)
    [ -z "$extra" ] || { echo "archive has files missing from the manifest: $extra" >&2; exit 1; }
    log "verified $(wc -l < /restore/MANIFEST.sha256) files created at $(cat /restore/CREATED_AT)"
    rm /restore/MANIFEST.sha256 /restore/CREATED_AT
    chown -R 1000:1000 /restore
    ;;
  apply)
    [ -n "$(ls -A /restore)" ] || { echo "/restore is empty; run check first" >&2; exit 1; }
    find /data -mindepth 1 -delete
    cp -a /restore/. /data/
    chown 1000:1000 /data
    log "replaced /data with the verified archive"
    ;;
  clear)
    find /restore -mindepth 1 -delete
    ;;
  *)
    echo "unknown mode: $mode" >&2
    exit 2
    ;;
esac
