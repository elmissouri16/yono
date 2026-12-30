#!/bin/zsh
# Makes a signing key for this Mac, once, so that macOS keeps Yono's permissions across builds.
# It lives in its own keychain and is worth nothing on other Macs. To undo: ./signing.sh --remove
set -e
done=
name="Yono Local Signing"
home=~/Library/Application\ Support/Yono\ Signing
keychain=~/Library/Keychains/yono-signing.keychain-db

listed() { security list-keychains -d user | sed 's/^ *"//; s/"$//' }

if [[ $1 == --remove ]]; then
  [[ -e $keychain ]] && security delete-keychain $keychain # Also takes it off the list.
  rm -f $home/password
  rmdir $home 2>/dev/null || true
  exit
fi

if [[ ! -e $keychain ]]; then
  umask 077
  mkdir -p $home
  openssl rand -hex 24 > $home/password
  tmp=$(mktemp -d)
  # A half-made keychain would look finished next time.
  trap 'rm -rf $tmp; [[ -n $done ]] || security delete-keychain $keychain 2>/dev/null' EXIT
  print "[req]\ndistinguished_name=dn\nx509_extensions=ext\nprompt=no\n[dn]\nCN=$name\n[ext]\nbasicConstraints=critical,CA:false\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=critical,codeSigning" > $tmp/conf
  /usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 7300 -config $tmp/conf -keyout $tmp/key -out $tmp/cert 2>/dev/null
  /usr/bin/openssl pkcs12 -export -inkey $tmp/key -in $tmp/cert -name $name -out $tmp/p12 -passout file:$home/password
  security create-keychain -p "$(<$home/password)" $keychain
  security set-keychain-settings $keychain # No locking after a while.
  security import $tmp/p12 -f pkcs12 -k $keychain -P "$(<$home/password)" -T /usr/bin/codesign > /dev/null
  security set-key-partition-list -S apple-tool:,apple: -s -k "$(<$home/password)" $keychain > /dev/null
  done=1
fi
# codesign finds only keys in keychains on this list. The others stay as they are.
before=("${(@f)$(listed)}")
if (( ! ${before[(Ie)$keychain]} )); then
  security list-keychains -d user -s $before $keychain
fi
security unlock-keychain -p "$(<$home/password)" $keychain
