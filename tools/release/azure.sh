# shellcheck shell=bash
# For release scripts to source: signing in to Azure from our workflow, with
# nothing kept anywhere. Forgejo vouches for the run, and Azure takes its word
# for runs on main of this repository only (azure-setup.sh sets that up). What
# it gives in return lasts an hour, and can do no more than sign.
#
# Wants the repository's variables AZURE_TENANT_ID, AZURE_CLIENT_ID,
# AZURE_VAULT (its name), AZURE_SIGNING_ENDPOINT (its host) and
# AZURE_SIGNING_PROFILE (account/profile), and `enable-openid-connect` in the job.

# Tokens go to curl as files, as others may see its arguments.
azure_vouch() {
  curl -fsS --retry 5 -H @<(printf 'Authorization: bearer %s\n' "$ACTIONS_ID_TOKEN_REQUEST_TOKEN") \
    "$ACTIONS_ID_TOKEN_REQUEST_URL&audience=api://AzureADTokenExchange" | jq -er .value
}

# A token for the Azure service $1.
azure_token() {
  local vouch answer
  vouch=$(azure_vouch)
  for wait in 5 15 30 60 0; do
    answer=$(curl -sS "https://login.microsoftonline.com/$AZURE_TENANT_ID/oauth2/v2.0/token" \
      -d grant_type=client_credentials -d "client_id=$AZURE_CLIENT_ID" \
      --data-urlencode "scope=$1/.default" \
      --data-urlencode client_assertion_type=urn:ietf:params:oauth:client-assertion-type:jwt-bearer \
      --data-urlencode client_assertion@<(printf %s "$vouch")) || answer='{}'
    jq -er '.access_token // empty' <<<"$answer" && return
    # (What was just set up takes minutes to be known everywhere.)
    [ "$wait" = 0 ] || sleep "$wait"
  done
  echo "Azure gave no token for $1: $(jq -r '.error_description // "no answer"' <<<"$answer")" >&2
  return 1
}

# Sign the Windows programs given, in place, for Windows to trust.
azure_sign_windows() {
  local token
  token=$(azure_token https://codesigning.azure.net)
  SIGNING_TOKEN="$token" jsign --storetype TRUSTEDSIGNING --keystore "$AZURE_SIGNING_ENDPOINT" \
    --storepass env:SIGNING_TOKEN --alias "$AZURE_SIGNING_PROFILE" \
    --name SuperBrick --url https://bricks.doridian.net "$@"
}

# What's on stdin, signed with the update key: r and s, in hex. The key itself
# never leaves the vault.
azure_sign_update() {
  local token hash key
  hash=$(openssl dgst -sha256 -binary | basenc --base64url | tr -d '=\n')
  token=$(azure_token https://vault.azure.net)
  # (With its version, which signing wants.)
  key=$(curl -fsS --retry 5 -H @<(printf 'Authorization: Bearer %s\n' "$token") \
    "https://$AZURE_VAULT.vault.azure.net/keys/update-signing?api-version=7.4" | jq -er .key.kid)
  jq -n --arg hash "$hash" '{alg: "ES256", value: $hash}' |
    curl -fsS --retry 5 -H @<(printf 'Authorization: Bearer %s\n' "$token") \
      -H 'Content-Type: application/json' -d @- \
      "$key/sign?api-version=7.4" |
    jq -er .value | tr -- '-_' '+/' | { read -r s; printf '%s==' "$s"; } | base64 -d | xxd -p -c 0
}
