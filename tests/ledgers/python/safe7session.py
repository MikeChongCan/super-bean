from time import sleep

__plugins__ = ['apply']
account = None


def apply(entries, options, action):
    global account
    if action == 'start':
        assert account is None
        account = entries[0].account
    else:
        if action == 'slow':
            sleep(0.2)
        assert account == entries[0].account
        entries[0].meta['session'] = account
        account = None
    return entries, []
