# Reached only when .zshrc did not already restore ZDOTDIR (a login shell that
# skipped .zshrc). Otherwise zsh reads the user's .zlogin from their directory.
__grammi_user=${GRAMMI_USER_ZDOTDIR:-$HOME}
if [[ -f $__grammi_user/.zlogin ]]; then
  source $__grammi_user/.zlogin
fi
unset __grammi_user

if [[ -n ${GRAMMI_USER_ZDOTDIR+x} ]]; then
  ZDOTDIR=$GRAMMI_USER_ZDOTDIR
else
  unset ZDOTDIR
fi
