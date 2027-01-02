# Glide's settings first, the user's own ~/.zshrc after them, so theirs win.
source "$ZDOTDIR/glide.zsh"
if [[ -n "$_glide_zdotdir" ]]; then
    export ZDOTDIR="$_glide_zdotdir"
else
    # A shell started from this one must read the user's files, not these.
    typeset +x ZDOTDIR
    ZDOTDIR="$HOME"
fi
unset _glide_zdotdir
[[ -r "$ZDOTDIR/.zshrc" ]] && source "$ZDOTDIR/.zshrc"
_glide_plugins
# zsh offers its first-run questions when the user has no startup files.
zsh-newuser-install() { : }
