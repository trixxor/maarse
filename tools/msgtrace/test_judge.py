"""The judge must catch each kind of fault. Run: python tools/msgtrace/test_judge.py"""
from judge import judge


def send(marker="m", expect="deliver"):
    return [{"node": "a", "ev": "send", "to": "b", "req": 1, "marker": marker, "expect": expect, "limit": 30, "wall": 0},
            {"node": "a", "ev": "sent", "req": 1, "msg": "01", "wall": 1}]


got = {"node": "b", "ev": "received", "text": "m", "wall": 900}
ack = {"node": "a", "ev": "acked", "msg": "01", "wall": 1500}


def rules(events):
    return sorted({p["rule"] for p in judge(events)[1]})


assert rules(send() + [got, ack]) == []
assert rules(send() + [ack]) == [1, 4], "told delivered, never arrived"
assert rules(send() + [got, got, ack]) == [2], "shown twice"
assert rules(send() + [got]) == [4], "sender never told"
assert rules(send() + []) == [4], "lost"
assert rules(send() + [dict(got, wall=40000), ack]) == [4], "too late"
assert rules(send(expect="wait") + [{"node": "a", "ev": "held", "msg": "01", "wall": 50}]) == []
assert rules(send(expect="wait") + [ack]) == [1], "claims delivery of a message that waits"
assert rules([send()[0]]) == [3, 4], "no answer to the send command"
print("judge: all cases caught")
