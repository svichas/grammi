# Restore ZDOTDIR before the user's rc. oh-my-zsh and similar read it, and would
# otherwise look inside this temporary directory and stall.
if [[ -n ${GRAMMI_USER_ZDOTDIR+x} ]]; then
  ZDOTDIR=$GRAMMI_USER_ZDOTDIR
else
  unset ZDOTDIR
fi

__grammi_user=${ZDOTDIR:-$HOME}
if [[ -f $__grammi_user/.zshrc ]]; then
  source $__grammi_user/.zshrc
fi
unset __grammi_user

# .zlogin is then the user's. Hooks stay, sourced by the path we were given.
if [[ -n ${GRAMMI_HOOKS:-} && -f $GRAMMI_HOOKS ]]; then
  source "$GRAMMI_HOOKS"
fi
