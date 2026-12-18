# Reached only when .zshrc did not already restore ZDOTDIR (a login shell that
# skipped .zshrc). Otherwise zsh reads the user's .zlogin from their directory.
__myterm_user=${MYTERM_USER_ZDOTDIR:-$HOME}
if [[ -f $__myterm_user/.zlogin ]]; then
  source $__myterm_user/.zlogin
fi
unset __myterm_user

if [[ -n ${MYTERM_USER_ZDOTDIR+x} ]]; then
  ZDOTDIR=$MYTERM_USER_ZDOTDIR
else
  unset ZDOTDIR
fi
