#!/usr/bin/env bash
# Set up what the release workflow signs with, once, as whoever owns the Azure
# subscription (`az login` first):
#   nix shell nixpkgs#azure-cli -c tools/release/azure-setup.sh GROUP ACCOUNT PROFILE [SPARE]
# GROUP has the Artifact Signing ACCOUNT, with the certificate PROFILE. Makes there
#  - an identity that only runs on this repository's main can act as,
#    and that may sign with PROFILE and with the update key, and nothing else;
#  - a key vault with the update key, which can't be taken out of it;
# and in the file SPARE a second update key, to be kept offline, for when the
# first can't be used any more. Then it sets the repository's variables, none of
# which is secret, and prints what goes in KEYS in crates/client/src/update/release.rs.
# Run again, it leaves what's there; leave out SPARE then, or it makes another.
set -euo pipefail
cd "$(dirname "$0")/../.."
[ $# = 3 ] || [ $# = 4 ] || { sed -n '2,5p' "$0" >&2; exit 1; }
group=$1 account=$2 profile=$3 spare=${4:-}
issuer=https://git.foxden.network/api/actions
# (Forgejo's numbers for the owner and the repository, so no other that's ever
# called the same will do.)
subject=repo:FoxDen-5/Brickstead-80:ref:refs/heads/main

subscription=$(az account show --query id -o tsv)
tenant=$(az account show --query tenantId -o tsv)
me=$(az ad signed-in-user show --query id -o tsv)
location=$(az group show -n "$group" --query location -o tsv)
scope="/subscriptions/$subscription/resourceGroups/$group"
# Names of vaults are for all the world.
vault="brickstead-$(printf %s "$scope" | sha256sum | cut -c1-8)"

for service in Microsoft.KeyVault Microsoft.ManagedIdentity; do
  az provider register -n "$service" --wait
done

echo "== identity"
az identity create -g "$group" -n brickstead-release -l "$location" -o none
client=$(az identity show -g "$group" -n brickstead-release --query clientId -o tsv)
principal=$(az identity show -g "$group" -n brickstead-release --query principalId -o tsv)
az identity federated-credential create -g "$group" --identity-name brickstead-release \
  -n forgejo-main --issuer "$issuer" --subject "$subject" \
  --audiences api://AzureADTokenExchange -o none

allow() { # ROLE SCOPE
  az role assignment create --assignee-object-id "$principal" \
    --assignee-principal-type ServicePrincipal --role "$1" --scope "$2" -o none
}

echo "== signing for Windows"
signing="$scope/providers/Microsoft.CodeSigning/codeSigningAccounts/$account"
endpoint=$(az resource show --ids "$signing" --query properties.accountUri -o tsv)
endpoint=${endpoint#https://} endpoint=${endpoint%%/*}
allow "Artifact Signing Certificate Profile Signer" "$signing/certificateProfiles/$profile"

echo "== update key"
az keyvault show -n "$vault" -o none 2>/dev/null ||
  az keyvault create -g "$group" -n "$vault" -l "$location" \
    --enable-rbac-authorization true --enable-purge-protection true -o none
vault_id=$(az keyvault show -n "$vault" --query id -o tsv)
az role assignment create --assignee-object-id "$me" --assignee-principal-type User \
  --role "Key Vault Crypto Officer" --scope "$vault_id" -o none
until az keyvault key list --vault-name "$vault" -o none 2>/dev/null; do
  echo "(waiting for Azure to know that you may)"; sleep 10
done
az keyvault key show --vault-name "$vault" -n update-signing -o none 2>/dev/null ||
  az keyvault key create --vault-name "$vault" -n update-signing --kty EC --curve P-256 --ops sign verify -o none
allow "Key Vault Crypto User" "$vault_id/keys/update-signing"

if [ -n "$spare" ] && [ ! -e "$spare" ]; then
  (umask 077 && openssl ecparam -name prime256v1 -genkey -noout -out "$spare")
fi

echo "== the repository's variables"
variables=$(fj actions variables list)
set_variable() {
  grep -qxF "$1 = $2" <<<"$variables" && return
  # (create's --force gives a conflict if it's there.)
  if grep -q "^$1 = " <<<"$variables"; then fj actions variables delete "$1"; fi
  fj actions variables create "$1" "$2"
}
set_variable AZURE_TENANT_ID "$tenant"
set_variable AZURE_CLIENT_ID "$client"
set_variable AZURE_VAULT "$vault"
set_variable AZURE_SIGNING_ENDPOINT "$endpoint"
set_variable AZURE_SIGNING_PROFILE "$account/$profile"

# (Not as tsv, which has them as Python writes bytes: b'...')
part() {
  az keyvault key show --vault-name "$vault" -n update-signing --query "key.$1" -o json |
    jq -er . | base64 -d | od -An -v -tx1 | tr -d ' \n'
}
x=$(part x) y=$(part y)
[[ "$x$y" =~ ^[0-9a-f]{128}$ ]] || { echo "that's no key: $x $y" >&2; exit 1; }
echo
echo "The public halves, for KEYS:"
echo "  update: 04$x$y"
[ -n "$spare" ] || exit 0
echo "  spare:  $(openssl ec -in "$spare" -pubout -outform DER 2>/dev/null | tail -c 65 | od -An -v -tx1 | tr -d ' \n')"
echo
echo "Now put $spare somewhere safe that's not on this computer, and delete it here."
