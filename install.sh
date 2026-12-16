#!/bin/sh
# Installs the built plugin without touching the copy Bitwig may have loaded:
# write to a temporary name, then swap it in with a rename. Overwriting a
# loaded plugin in place crashes the running instance.
set -e
cd "$(dirname "$0")/target/bundled"
mkdir -p ~/.clap ~/.vst3
cp "Wavedrift.clap" ~/.clap/".Wavedrift.clap.new" && mv -f ~/.clap/".Wavedrift.clap.new" ~/.clap/"Wavedrift.clap"
rm -rf ~/.vst3/".Wavedrift.vst3.new" && cp -r "Wavedrift.vst3" ~/.vst3/".Wavedrift.vst3.new"
rm -rf ~/.vst3/".Wavedrift.vst3.old"
[ -e ~/.vst3/"Wavedrift.vst3" ] && mv ~/.vst3/"Wavedrift.vst3" ~/.vst3/".Wavedrift.vst3.old"
mv ~/.vst3/".Wavedrift.vst3.new" ~/.vst3/"Wavedrift.vst3"
echo "Installed Wavedrift (restart Bitwig or re-add the plugin to use the new version)"
