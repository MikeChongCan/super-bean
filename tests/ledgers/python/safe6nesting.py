from collections import namedtuple

from beancount.core.amount import Amount
from beancount.core.number import D

__plugins__ = ['apply']
NestedMetadata = namedtuple('NestedMetadata', 'source message entry')


def apply(entries, options, depth):
    value = Amount(D('1.00'), 'USD')
    for _ in range(int(depth)):
        value = {'value': value}
    txn = entries[-1]
    txn.postings[0] = txn.postings[0]._replace(meta={'nested': value})
    if depth == '1':
        return entries, []
    return entries, [NestedMetadata(txn.meta, 'nested metadata', txn)]
