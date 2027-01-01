"""Cross-check a disposable free input trial from native and Lua evidence."""
import re
from pathlib import Path
import sys


def verify(log, mode):
    if mode not in ('barter', 'pickup'):
        raise ValueError('Unknown mode')
    actions = re.findall(r'\[HARNESS_FREE\] ([^\r\n]+)', log)
    expected = ['opened', 'submitted'] + (['confirmed'] if mode == 'pickup' else [])
    target = 'arrille' if mode == 'barter' else 'misc_com_wood_cup_01'
    if (len(actions) != len(expected)+2 or actions[1:-1] != expected
            or not re.fullmatch(fr'start mode={mode} actor={target} count=\d+ gold=\d+', actions[0])):
        raise ValueError(f'Unexpected trial: {actions}')
    trade = re.findall(r'\[HARNESS_BARTER\] ([^\r\n]+)', log)
    paid = 0
    if mode == 'barter':
        if len(trade) != 4:
            raise ValueError(f'Incomplete trade: {trade}')
        match = re.fullmatch(r'ticket=([0-9]+) price=([1-9][0-9]*)', trade[2])
        if not match:
            raise ValueError('Invalid offer')
        ticket, price = match.groups()
        paid = int(price)
        if trade != [f'ticket={ticket} {event}' for event in ('claimed=1','opened=1',f'price={paid}','purchased=1')]:
            raise ValueError('Multiple or unconfirmed offers')
        if paid > 1000 or not actions[0].endswith('gold=1000'):
            raise ValueError('Wrong trading funds')
    elif trade:
        raise ValueError('Pickup unexpectedly involved a trader')
    if actions[-1] != f'done mode={mode} delta=1 paid={paid}':
        raise ValueError('Inventory or gold mismatch')
    return actions[-1]


if __name__ == '__main__':
    print(verify(Path(sys.argv[1]).read_text(errors='replace'), sys.argv[2]))
