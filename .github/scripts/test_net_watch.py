"""net_watch.py reads strace and judges it right: what it must catch, and what it must let through."""
import os
import socket
import struct
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import net_watch as nw  # noqa: E402

GH = "198.18.0.1"
NAMES = {GH: "api.github.com"}


def judge(lines, allowed=(), required=(), asked=(), names=NAMES):
    t = nw.Trace("\n".join(lines))
    return nw.judge(t, names, list(asked), set(allowed), set(required))


class Reading(unittest.TestCase):
    def test_an_allowed_tcp_connection_passes_and_counts_as_reached(self):
        line = f'100<archtoys> connect(12<TCP:[9001]>, {{sa_family=AF_INET, sin_port=htons(443), sin_addr=inet_addr("{GH}")}}, 16) = -1 ENETUNREACH (Network is unreachable)'
        self.assertEqual(judge([line], allowed={"api.github.com"}, required={"api.github.com"}), [])

    def test_a_name_that_isnt_allowed_fails_with_the_name_and_program(self):
        line = f'100<archtoys> connect(12<TCP:[9001]>, {{sa_family=AF_INET, sin_port=htons(443), sin_addr=inet_addr("{GH}")}}, 16) = -1 ENETUNREACH'
        bad = judge([line])
        self.assertEqual(len(bad), 1)
        self.assertIn("api.github.com", bad[0])
        self.assertIn("archtoys (pid 100", bad[0])

    def test_an_address_no_lookup_gave_fails(self):
        bad = judge(['7<curl> connect(5<TCP:[1]>, {sa_family=AF_INET, sin_port=htons(80), sin_addr=inet_addr("93.184.215.14")}, 16) = -1 ENETUNREACH'])
        self.assertIn("93.184.215.14", bad[0])
        self.assertIn("no DNS lookup", bad[0])

    def test_dns_to_loopback_and_unix_sockets_are_fine(self):
        lines = [
            '100<archtoys> connect(5<UDP:[5]>, {sa_family=AF_INET, sin_port=htons(53), sin_addr=inet_addr("127.0.0.1")}, 16) = 0',
            '100<archtoys> sendmmsg(5<UDP:[127.0.0.1:41000->127.0.0.1:53]>, [{msg_hdr={msg_name=NULL, msg_namelen=0, msg_iov=[{iov_base="\\x12", iov_len=30}], msg_iovlen=1, msg_controllen=0, msg_flags=0}, msg_len=30}], 2, MSG_NOSIGNAL) = 2',
            '100<archtoys> connect(3<UNIX-STREAM:[77]>, {sa_family=AF_UNIX, sun_path="/run/user/1000/bus"}, 110) = 0',
            '100<archtoys> sendmsg(3<UNIX-STREAM:[77->78]>, {msg_name=NULL, msg_namelen=0, msg_iov=[{iov_base="l", iov_len=1}], msg_iovlen=1, msg_controllen=0, msg_flags=0}, MSG_NOSIGNAL) = 1',
            '100<archtoys> sendto(4<NETLINK:[ROUTE:100]>, [{nlmsg_len=20}], 20, 0, {sa_family=AF_NETLINK, nl_pid=0, nl_groups=00000000}, 12) = 20',
            '100<archtoys> connect(6<UDPv6:[9]>, {sa_family=AF_INET6, sin6_port=htons(53), sin6_flowinfo=htonl(0), inet_pton(AF_INET6, "::1", &sin6_addr), sin6_scope_id=0}, 28) = 0',
            '100<archtoys> connect(5<UDP:[5]>, {sa_family=AF_UNSPEC, sa_data="\\0\\0"}, 16) = 0',
        ]
        self.assertEqual(judge(lines), [])

    def test_ipv6_out_fails(self):
        bad = judge(['9<python3> connect(3<TCPv6:[1]>, {sa_family=AF_INET6, sin6_port=htons(443), sin6_flowinfo=htonl(0), inet_pton(AF_INET6, "2001:db8::1", &sin6_addr), sin6_scope_id=0}, 28) = -1 ENETUNREACH'])
        self.assertIn("2001:db8::1", bad[0])

    def test_a_send_on_a_connected_socket_is_placed_by_its_peer(self):
        bad = judge(['9<x> sendto(4<UDP:[10.0.0.2:5000->203.0.113.8:9]>, "x", 1, 0, NULL, 0) = 1'])
        self.assertIn("203.0.113.8", bad[0])
        self.assertIn("sendto", bad[0])

    def test_sendmsg_with_an_address(self):
        bad = judge(['9<x> sendmsg(4<UDP:[6]>, {msg_name={sa_family=AF_INET, sin_port=htons(9), sin_addr=inet_addr("203.0.113.9")}, msg_namelen=16, msg_iov=[{iov_base="x", iov_len=1}], msg_iovlen=1, msg_controllen=0, msg_flags=0}, 0) = 1'])
        self.assertIn("203.0.113.9", bad[0])

    def test_a_socket_it_cant_place_fails_closed(self):
        bad = judge(['9<x> sendto(4<TCP:[6]>, "x", 1, 0, NULL, 0) = -1 EPIPE'])
        self.assertIn("no address this test can see", bad[0])
        bad = judge(['9<x> sendto(4, "x", 1, 0, NULL, 0) = 1'])
        self.assertIn("didn't name", bad[0])

    def test_an_unknown_family_fails_closed(self):
        bad = judge(['9<x> connect(4<AF_PACKET:[6]>, {sa_family=AF_PACKET, sll_protocol=htons(ETH_P_ALL)}, 20) = 0'])
        self.assertIn("doesn't know", bad[0])

    def test_unfinished_and_resumed_halves_join(self):
        lines = [f'100<archtoys> connect(12<TCP:[9001]>, {{sa_family=AF_INET, sin_port=htons(443), sin_addr=inet_addr("{GH}")}}, 16 <unfinished ...>',
                 '101<curl> execve("/usr/bin/curl", ["curl"], 0x7ffd /* 3 vars */) = 0',
                 '100<archtoys> <... connect resumed>) = -1 ENETUNREACH']
        bad = judge(lines)
        self.assertEqual(len(bad), 1)
        self.assertIn("api.github.com", bad[0])

    def test_a_call_that_never_finished_is_still_judged(self):
        # killed inside connect(): no resumed half, the address is in the first one (CodeRabbit, PR #100)
        lines = ['100<archtoys> connect(12<TCP:[9001]>, {sa_family=AF_INET, sin_port=htons(443), sin_addr=inet_addr("203.0.113.7")}, 16 <unfinished ...>',
                 '100<archtoys> +++ killed by SIGKILL +++']
        bad = judge(lines)
        self.assertEqual(len(bad), 1, bad)
        self.assertIn("203.0.113.7", bad[0])
        self.assertIn("never finished", bad[0])

    def test_a_line_it_cant_read_fails_the_run(self):
        self.assertIn("couldn't read", judge(["garbage that isn't strace"])[0])
        self.assertIn("couldn't read", judge(["100<x> <... connect resumed>) = 0"])[0])

    def test_strace_complaints_fail_the_run(self):
        self.assertIn("strace itself", judge(["strace: ptrace(PTRACE_SEIZE, 1): Operation not permitted"])[0])

    def test_a_feature_that_never_went_online_proved_nothing(self):
        bad = judge([], allowed={"ha.mr"}, required={"ha.mr"})
        self.assertIn("never tried to reach ha.mr", bad[0])

    def test_lookups_are_told_apart_from_connections(self):
        bad = judge([], asked=[(0, "tracker.example", "A")])
        self.assertIn("looked up tracker.example", bad[0])
        self.assertIn("a lookup only", bad[0])

    def test_the_program_and_who_started_it_are_named(self):
        lines = ['50<archtoys> execve("/tmp/archtoys", ["/tmp/archtoys", "--update"], 0x1 /* 2 vars */) = 0',
                 '50<archtoys> clone3({flags=CLONE_VM, exit_signal=SIGCHLD}, 88) = 51',
                 '51<curl> execve("/usr/bin/curl", ["curl", "-sS", "https://x.example"], 0x1 /* 2 vars */) = 0',
                 '51<curl> connect(5<TCP:[1]>, {sa_family=AF_INET, sin_port=htons(443), sin_addr=inet_addr("203.0.113.1")}, 16) = -1 ENETUNREACH']
        bad = judge(lines)
        self.assertIn("curl (pid 51, curl -sS https://x.example), started by archtoys (pid 50, /tmp/archtoys --update)", bad[0])
        # as strace -Y really writes it: the child's name after its pid, the call in two halves
        lines[1:3] = ['50<archtoys> clone(child_stack=0x1, flags=CLONE_VM|CLONE_VFORK|SIGCHLD <unfinished ...>',
                      '51<archtoys> execve("/usr/bin/curl", ["curl", "-sS", "https://x.example"], 0x1 /* 5 vars */ <unfinished ...>',
                      '50<archtoys> <... clone resumed>)              = 51<curl>',
                      '51<curl> <... execve resumed>)          = 0']
        self.assertIn("curl (pid 51, curl -sS https://x.example), started by archtoys (pid 50", judge(lines)[0])


class FakeDNSAnswers(unittest.TestCase):
    def test_a_records_get_their_own_address_and_are_remembered(self):
        dns = nw.FakeDNS(port=0)
        q = struct.pack(">HHHHHH", 7, 0x0100, 1, 0, 0, 0) + b"\x03api\x06github\x03com\x00" + struct.pack(">HH", 1, 1)
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.settimeout(3)
        s.sendto(q, ("127.0.0.1", dns.port))
        reply = s.recv(512)
        self.assertEqual(reply[-4:], socket.inet_aton(dns.names["api.github.com"]))
        self.assertTrue(dns.names["api.github.com"].startswith("198.18."))
        self.assertEqual(dns.asked[0][1:], ("api.github.com", "A"))
        q6 = q[:-4] + struct.pack(">HH", 28, 1)
        s.sendto(q6, ("127.0.0.1", dns.port))
        self.assertEqual(struct.unpack(">H", s.recv(512)[6:8])[0], 0)  # AAAA: no answers
        s.close()
        dns.sock.close()


if __name__ == "__main__":
    unittest.main()
