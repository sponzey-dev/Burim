# Use the login shell's usual startup files. Keep redirection to this directory
# only until the login shell has finished reading its startup files.
if (( ${+BURIM_USER_ZDOTDIR} )); then
  ZDOTDIR=$BURIM_USER_ZDOTDIR
else
  unset ZDOTDIR
fi
if [[ -r "${ZDOTDIR:-$HOME}/$_burim_startup" ]]; then
  builtin source -- "${ZDOTDIR:-$HOME}/$_burim_startup"
fi
if (( ${+ZDOTDIR} )); then
  export BURIM_USER_ZDOTDIR=$ZDOTDIR
else
  unset BURIM_USER_ZDOTDIR
fi

if [[ $_burim_startup == .zlogin ]]; then
  unset BURIM_USER_ZDOTDIR
  if (( ! ${+aliases[codex]} && ! ${+functions[codex]} )); then
    function codex {
      local executable
      executable=$(whence -p codex) || { command codex "$@"; return; }
      "$BURIM_AGENT_HELPER" --burim-agent-launch codex "$executable" "$@"
    }
  fi
  if (( ! ${+aliases[claude]} && ! ${+functions[claude]} )); then
    function claude {
      local executable
      executable=$(whence -p claude) || { command claude "$@"; return; }
      "$BURIM_AGENT_HELPER" --burim-agent-launch claude "$executable" "$@"
    }
  fi
else
  export ZDOTDIR=$BURIM_AGENT_RUNTIME
fi
unset _burim_startup
