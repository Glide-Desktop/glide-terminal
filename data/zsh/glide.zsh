# Glide's zsh: history, completion, keys and a quiet prompt.
# Colours are the terminal's own, so the prompt follows light, dark and every profile.

HISTFILE="${XDG_STATE_HOME:-$HOME/.local/state}/zsh/history"
HISTSIZE=50000
SAVEHIST=50000
[[ -d "${HISTFILE:h}" ]] || mkdir -p -m 700 "${HISTFILE:h}"
setopt share_history hist_ignore_dups hist_ignore_space hist_reduce_blanks
setopt auto_cd interactive_comments no_beep prompt_subst

# Completion
autoload -Uz compinit
_glide_cache="${XDG_CACHE_HOME:-$HOME/.cache}/zsh"
[[ -d "$_glide_cache" ]] || mkdir -p "$_glide_cache"
compinit -i -d "$_glide_cache/zcompdump-$ZSH_VERSION"
unset _glide_cache
zstyle ':completion:*' menu select
zstyle ':completion:*' matcher-list '' 'm:{[:lower:]}={[:upper:]}'
zstyle ':completion:*' list-colors 'di=34' 'ln=36' 'ex=32' 'ma=7'
zstyle ':completion:*:descriptions' format '%F{244}%d%f'
zstyle ':completion:*' group-name ''

# Keys
bindkey -e
autoload -Uz up-line-or-beginning-search down-line-or-beginning-search
zle -N up-line-or-beginning-search
zle -N down-line-or-beginning-search
bindkey '^[[A' up-line-or-beginning-search '^[OA' up-line-or-beginning-search
bindkey '^[[B' down-line-or-beginning-search '^[OB' down-line-or-beginning-search
bindkey '^[[H' beginning-of-line '^[OH' beginning-of-line
bindkey '^[[F' end-of-line '^[OF' end-of-line
bindkey '^[[3~' delete-char '^[[1;5C' forward-word '^[[1;5D' backward-word
bindkey '^[[3;5~' kill-word '^H' backward-kill-word '^[[Z' reverse-menu-complete

alias ls='ls --color=auto' grep='grep --color=auto'

# Prompt
zmodload zsh/datetime
autoload -Uz add-zsh-hook
typeset -g _glide_branch= _glide_dirty= _glide_took= _glide_started= _glide_git_fd=
VIRTUAL_ENV_DISABLE_PROMPT=1

_glide_preexec() { _glide_started=$EPOCHREALTIME }

_glide_precmd() {
    _glide_took=
    if [[ -n "$_glide_started" ]]; then
        local -i s=$(( EPOCHREALTIME - _glide_started ))
        if (( s >= 3600 )); then _glide_took="$((s / 3600))h $((s % 3600 / 60))m"
        elif (( s >= 60 )); then _glide_took="$((s / 60))m $((s % 60))s"
        elif (( s >= 5 )); then _glide_took="${s}s"
        fi
    fi
    _glide_started=

    _glide_branch= _glide_dirty=
    if [[ -n "$_glide_git_fd" ]]; then
        zle -F "$_glide_git_fd" 2>/dev/null
        exec {_glide_git_fd}<&-
        _glide_git_fd=
    fi
    (( $+commands[git] )) || return
    _glide_branch="$(git symbolic-ref --short -q HEAD 2>/dev/null || git rev-parse --short HEAD 2>/dev/null)"
    [[ -n "$_glide_branch" ]] || return
    # A large repository must not hold the prompt back, so the dot arrives later.
    exec {_glide_git_fd}< <(GIT_OPTIONAL_LOCKS=0 git status --porcelain 2>/dev/null | head -c 1)
    zle -F "$_glide_git_fd" _glide_git_ready
}

_glide_git_ready() {
    local change=
    read -r -u "$1" -k 1 change 2>/dev/null
    zle -F "$1"
    exec {1}<&-
    _glide_git_fd=
    [[ -n "$change" ]] || return
    _glide_dirty=1
    zle reset-prompt
}

add-zsh-hook preexec _glide_preexec
add-zsh-hook precmd _glide_precmd

_glide_host='${SSH_CONNECTION:+%F{244\}%n@%m%f }'
_glide_path='%(4~|…/%2~|%~)'
_glide_git='${_glide_branch:+ %F{244\}${_glide_branch//\%/%%}%f}${_glide_dirty:+%F{yellow\} •%f}'
_glide_env='${VIRTUAL_ENV:+ %F{244\}${${VIRTUAL_ENV:t}//\%/%%}%f}'
_glide_time='${_glide_took:+ %F{244\}$_glide_took%f}'
_glide_sign='%(?.%F{blue}.%F{red})%(!.#.❯)%f '
PROMPT="$_glide_host$_glide_path$_glide_git$_glide_env$_glide_time $_glide_sign"
PROMPT2='%F{244}…%f '
unset _glide_host _glide_path _glide_git _glide_env _glide_time _glide_sign

# Suggestions and highlighting load after the user's ~/.zshrc: highlighting has to wrap every widget.
ZSH_AUTOSUGGEST_HIGHLIGHT_STYLE='fg=244'
ZSH_AUTOSUGGEST_STRATEGY=(history completion)
typeset -gA ZSH_HIGHLIGHT_STYLES
ZSH_HIGHLIGHT_STYLES=(
    default none  unknown-token 'fg=red'  reserved-word none
    command none  builtin none  function none  alias none  precommand none
    path none  globbing 'fg=magenta'  commandseparator 'fg=244'
    single-quoted-argument 'fg=green'  double-quoted-argument 'fg=green'  dollar-quoted-argument 'fg=green'
    single-hyphen-option none  double-hyphen-option none
    redirection 'fg=244'  comment 'fg=244'
)

_glide_plugins() {
    local root plugin
    for plugin in zsh-autosuggestions zsh-syntax-highlighting; do
        for root in /usr/share/zsh/plugins /usr/share; do
            [[ -r "$root/$plugin/$plugin.zsh" ]] || continue
            (( $+functions[_zsh_autosuggest_start] )) && [[ $plugin == zsh-autosuggestions ]] && break
            (( $+functions[_zsh_highlight] )) && [[ $plugin == zsh-syntax-highlighting ]] && break
            source "$root/$plugin/$plugin.zsh"
            break
        done
    done
    unfunction _glide_plugins
}
