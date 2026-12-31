#!/usr/bin/env bash
# Einmalige Einrichtung oder bewusster Wechsel des Worker-Schlüssels.
set -euo pipefail
set +x
umask 077
cd "$(dirname "$0")/.."
projekt=${1:?Supabase-Projektkennung angeben}
repo=dytonpictures/update-agent
[[ "$projekt" =~ ^[a-z0-9]{20}$ ]] || { echo "Ungültige Projektkennung" >&2; exit 1; }

# Vor der Migration die benötigten Zugriffe prüfen.
gh variable list --repo "$repo" >/dev/null
gh secret list --repo "$repo" >/dev/null
supabase link --project-ref "$projekt"
supabase db push --linked
supabase functions deploy reports --project-ref "$projekt"

datei=$(mktemp)
trap 'rm -f -- "$datei"' EXIT
token=$(openssl rand -hex 32)
printf 'REPORT_WORKER_TOKEN=%s\n' "$token" > "$datei"
supabase secrets set --project-ref "$projekt" --env-file "$datei"
printf '%s' "$token" | gh secret set REPORT_WORKER_TOKEN --repo "$repo"
gh variable set REPORT_PROJECT_REF --repo "$repo" --body "$projekt"
echo "Berichtsserver eingerichtet. Die Projektkennung gilt ab dem nächsten Windows-Build."
