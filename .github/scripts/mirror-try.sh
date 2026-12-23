# Sourced in a distro container:
#   . /scripts/mirror-try.sh
#   mirror_try apt-get update -qq
# Ubuntu's servers sometimes take 10 to 40 minutes, so after MIRROR_LIMIT s (a normal run is under a
# minute) it switches to Azure's mirror for good and retries. Without /etc/apt the command just runs.
mirror_try() {
  [ -d /etc/apt ] || { "$@"; return; }
  _limit="${MIRROR_LIMIT:-180}"
  _rc=0
  timeout -k 10 "$_limit" "$@" || _rc=$?
  case "$_rc" in
    124 | 137) ;;
    *) return "$_rc" ;;
  esac
  echo "::warning::Ubuntu's package servers took over $_limit s, trying again with Azure's Ubuntu mirror"
  grep -rlE --include='*.list' --include='*.sources' 'http://(archive|security)\.ubuntu\.com' /etc/apt \
    | xargs -r sed -i -E 's#http://(archive|security)\.ubuntu\.com#http://azure.archive.ubuntu.com#'
  "$@"
}
