# Read by the zsh that Glide Terminal starts with ZDOTDIR pointing here.
[[ -r ~/.zshenv ]] && source ~/.zshenv
# ~/.zshenv may move ZDOTDIR; .zshrc below must still be the next file read.
if [[ "$ZDOTDIR" != "${${(%):-%x}:h}" ]]; then
    typeset -g _glide_zdotdir="$ZDOTDIR"
    ZDOTDIR="${${(%):-%x}:h}"
fi
