/* SPDX-License-Identifier: MIT */
/*
 * Per-kernel-version struct-offset table for the KPM backend.
 *
 * WHY THIS EXISTS
 * ---------------
 * KernelPatch resolves *symbol addresses* at load time (runtime
 * `kallsyms_lookup_name`), so one `.kpm` binary loads across many kernels.
 * It does NOT give us struct *field* offsets — those changed across
 * versions and the compiler can't compute them because we never include
 * the real kernel headers (`-nostdinc`). So we keep a small offset table
 * keyed on the running kernel version, selected at init.
 *
 * One source plus this runtime table produces one binary for the supported
 * kernel families. Offsets are derived from the matching AOSP or DDK kernel
 * sources and then exercised by a booted QEMU image. A new or
 * changed table must pass the KPM harness (see kmod/kpm/README.md) before it
 * ships. This validates the reference configurations used by CI; it does not
 * imply testing on every vendor kernel or physical device.
 */
#ifndef VPNHIDE_KVER_OFFSETS_H
#define VPNHIDE_KVER_OFFSETS_H

/* KernelPatch exposes the running kernel version as `kver` (see
 * <kpmodule.h>). Encoding matches LINUX_VERSION_CODE: (a<<16)|(b<<8)|c. */
#define VPNHIDE_KVER(a, b, c) (((a) << 16) + ((b) << 8) + (c))
#define VPNHIDE_KVER_FAMILY(k, a, b) \
	(((k) >> 8) == (VPNHIDE_KVER(a, b, 0) >> 8))

struct vpnhide_offsets {
	/* sk_buff.len — saved before a netlink fill, restored via skb_trim. */
	unsigned int skb_len;

	/* net_device.name — first member (@0) up to 6.6; 6.12 moved it behind
	 * the new cacheline-group reorg (@296). */
	unsigned int netdev_name;

	/* Socket binding interception. `socket_sk` is offsetof(struct socket,
	 * sk); `sock_net` is offsetof(struct sock_common, skc_net), whose
	 * possible_net_t payload is the struct net*. The sockptr_t and additional
	 * sk_setsockopt ABI gates are version-derived in vpnhide_kpm.c because they
	 * are function-signature changes, not struct offsets. */
	unsigned int socket_sk;
	unsigned int sock_net;

	/* seq_file.{buf,size,count} — size bounds output and marks overflow. */
	unsigned int seqfile_buf;
	unsigned int seqfile_size;
	unsigned int seqfile_count;

	/* in_ifaddr.ifa_dev (-> in_device.dev -> net_device). */
	unsigned int in_ifaddr_ifa_dev;
	unsigned int in_device_dev;

	/* inet6_ifaddr.idev (-> inet6_dev.dev -> net_device). */
	unsigned int inet6_ifaddr_idev;
	unsigned int inet6_dev_dev;

	/* inet{,6}_fill_ifaddr ABI:
	 *   4.x:  (skb, ifa, portid, seq, event, flags) => hook_wrap argno 6
	 *   5.x+: (skb, ifa, fillargs)                  => hook_wrap argno 3 */
	unsigned int addr_fill_argno;

	/* IPv4 route dump (fib_dump_info): fib_rt_info.fi=0, fib_nh_common.nhc_dev=0
	 * (constants). These three vary per version; for the legacy single-nexthop
	 * route: dev = *(fi + fib_info_fib_nh + nhc_dev). fib_info_nh != 0 marks a
	 * nexthop-object route (not unpacked yet). 0 => hook bails (no guessing). */
	unsigned int fib_info_fib_nhs;
	unsigned int fib_info_nh;
	unsigned int fib_info_fib_nh;

	/* fib_dump_info arg shape (its fib_info moved across versions):
	 *   fib_dump_fi_arg     = args[] index of the fib_info/fib_rt_info ptr
	 *                         (0 => hook not installed for this version)
	 *   fib_dump_fi_via_fri = 1 if that arg is a fib_rt_info* (fi=*(arg+0),
	 *                         5.6+), 0 if it is the fib_info* directly (<5.6).
	 * Always hooked as a 12-arg frame; only this one arg is read. */
	unsigned int fib_dump_fi_arg;
	int fib_dump_fi_via_fri;

	/* IPv6 route dump (rt6_fill_node): fib6_info.nh != 0 => nexthop object;
	 * else dev = *(rt + fib6_info_fib6_nh) (fib6_nh[0].nhc_dev). */
	unsigned int fib6_info_nh;
	unsigned int fib6_info_fib6_nh;

	/* fib6_info.fib6_dst (struct rt6key { in6_addr addr@0; int plen@16; }) —
	 * the destination of an IPv6 route, used to spot a public /128 host-route
	 * pinned to a physical uplink. 0 disables that check for this version
	 * (e.g. the pre-fib6_info 4.9/4.14 rt6_info path, and kernels that
	 * the QEMU matrix can't validate — a wrong offset here would fault). */
	unsigned int fib6_info_fib6_dst;

	/* Pre-fib6_info kernels (<= 4.14): rt6_fill_node takes a struct rt6_info*
	 * (which begins with a struct dst_entry), not a fib6_info. When
	 * rt6_via_dst is set, dev = *(rt + rt6_dst_dev) (dst_entry.dev), and the
	 * route's destination is rt6_info.rt6i_dst (a rt6key) at rt6_dst (the
	 * fib6_info_fib6_dst above is for the fib6_info path; 0 disables the v6
	 * host-route check). */
	int rt6_via_dst;
	unsigned int rt6_dst_dev;
	unsigned int rt6_dst;

	/* Policy rules (fib_nl_fill_rule -> struct fib_rule). */
	unsigned int fib_rule_table;
	unsigned int fib_rule_iifname;
	unsigned int fib_rule_oifname;
	unsigned int fib_rule_uid_start;
	unsigned int fib_rule_uid_end;
};

/* VFS object layouts used only by the optional filesystem hook group. Keep
 * them separate from vpnhide_offsets so 6.1 and 6.6 can continue sharing the
 * much larger network-layout table even though struct file diverged in 6.6. */
struct vpnhide_vfs_offsets {
	unsigned int file_f_path;
	unsigned int path_dentry;
};

/* NULL SIOCGIFCONF count walk. Layouts are independently derived from prepared
 * reference headers/configurations or the actual reference Image instructions;
 * do not extrapolate a missing family. A symbol alone does not prove live use.
 */
struct vpnhide_ifconf_offsets {
	unsigned int net_dev_base_head;
	unsigned int netdev_dev_list;
	unsigned int netdev_ip_ptr;
	unsigned int in_device_ifa_list;
	unsigned int in_ifaddr_next;
	unsigned int in_ifaddr_label;
	unsigned int sock_from_file_args;
};
/* Exact reference configurations, not a claim about every vendor layout.
 * android12/13-5.10 differ even within one Linux minor family. All candidates
 * must validate the actual socket namespace, object owners and kernel count;
 * more than one matching layout is ambiguous and cannot authorize a rewrite.
 */
/* Legacy reference Images: derived from the actual dev_ioctl/dev_ifconf and
 * inet_gifconf machine code; see the dated qualification record. */
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_4_4[] = {
	{ 272, 80, 696, 16, 16, 72, 2 },
};
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_4_9[] = {
	{ 288, 80, 720, 16, 16, 72, 2 },
};
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_4_14[] = {
	{ 272, 80, 704, 16, 16, 72, 2 },
	{ 272, 80, 728, 16, 16, 72, 2 }, /* WIRELESS_EXT and VLAN_8021Q */
};
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_4_19[] = {
	{ 272, 80, 696, 16, 16, 76, 2 },
};
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_4_19_backport[] = {
	{ 264, 80, 720, 16, 16, 76, 1 },
};
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_5_4[] = {
	{ 144, 80, 720, 16, 16, 76, 2 },
};
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_5_10[] = {
	{ 144, 72, 720, 16, 16, 76, 2 }, /* android12 */
	{ 144, 72, 728, 16, 16, 76, 2 }, /* android13 */
};
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_5_15[] = {
	{ 144, 64, 744, 16, 16, 76, 1 }, /* android13 + android14 */
};
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_6_1[] = {
	{ 144, 64, 720, 16, 16, 76, 1 },
};
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_6_6[] = {
	{ 144, 64, 728, 16, 16, 76, 1 },
};
static const struct vpnhide_ifconf_offsets vpnhide_ifconf_off_6_12[] = {
	{ 144, 352, 968, 16, 16, 76, 1 },
};
static inline const struct vpnhide_ifconf_offsets *
vpnhide_select_ifconf_offsets(unsigned int kver, int backported_419,
			      unsigned int *count)
{
	*count = 1;
	if (VPNHIDE_KVER_FAMILY(kver, 4, 4))
		return vpnhide_ifconf_off_4_4;
	if (VPNHIDE_KVER_FAMILY(kver, 4, 9))
		return vpnhide_ifconf_off_4_9;
	if (VPNHIDE_KVER_FAMILY(kver, 4, 14)) {
		*count = 2;
		return vpnhide_ifconf_off_4_14;
	}
	if (VPNHIDE_KVER_FAMILY(kver, 4, 19))
		return backported_419 ? vpnhide_ifconf_off_4_19_backport :
					vpnhide_ifconf_off_4_19;
	if (VPNHIDE_KVER_FAMILY(kver, 5, 4))
		return vpnhide_ifconf_off_5_4;
	if (VPNHIDE_KVER_FAMILY(kver, 5, 10)) {
		*count = 2;
		return vpnhide_ifconf_off_5_10;
	}
	if (VPNHIDE_KVER_FAMILY(kver, 5, 15))
		return vpnhide_ifconf_off_5_15;
	if (VPNHIDE_KVER_FAMILY(kver, 6, 1))
		return vpnhide_ifconf_off_6_1;
	if (VPNHIDE_KVER_FAMILY(kver, 6, 6))
		return vpnhide_ifconf_off_6_6;
	if (VPNHIDE_KVER_FAMILY(kver, 6, 12))
		return vpnhide_ifconf_off_6_12;
	*count = 0;
	return 0;
}

static const struct vpnhide_vfs_offsets vpnhide_vfs_off_through_6_1 = {
	.file_f_path = 16,
	.path_dentry = 8,
};

static const struct vpnhide_vfs_offsets vpnhide_vfs_off_6_6 = {
	.file_f_path = 168,
	.path_dentry = 8,
};

static const struct vpnhide_vfs_offsets vpnhide_vfs_off_6_12 = {
	.file_f_path = 64,
	.path_dentry = 8,
};

/*
 * GKI 6.1 (android14-6.1, derived from AOSP common source + QEMU-validated).
 * Also covers 6.6 (android15-6.6): every offset here is byte-identical on 6.6,
 * exercised by a separate harness run on a DDK-built 6.6 GKI Image.
 * The 6.1 and 6.6 GKI headers place idev at 216 (also verified on Pixel
 * 6.1 via BTF). Check RTM_GETADDR directly: getifaddrs can omit the
 * address when the link is hidden even with a wrong idev offset.
 * fib_dump_info uses the fib_rt_info* form (arg 4, like 5.10); fib_info and
 * fib_rule layouts match 5.10; fib6_info has an ANDROID_KABI_RESERVE before
 * fib6_nh[].
 */
static const struct vpnhide_offsets vpnhide_off_6_1 = {
	.skb_len = 112, /* modern head + _nfct (conntrack on in GKI 6.1) */
	.netdev_name = 0,
	.socket_sk = 24,
	.sock_net = 48,
	.seqfile_buf = 0,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev = 24,
	.in_device_dev = 0,
	.inet6_ifaddr_idev = 216,
	.inet6_dev_dev = 0,
	.addr_fill_argno = 3,
	/* fib_info identical to 5.10: fib_nhs@96, nh@104, fib_nh[]@128. */
	.fib_info_fib_nhs = 96,
	.fib_info_nh = 104,
	.fib_info_fib_nh = 128,
	.fib_dump_fi_arg = 4, /* fib_rt_info* form (5.6+) */
	.fib_dump_fi_via_fri = 1,
	/* fib6_info: bitfield@136, rcu@144, nh@160, ANDROID_KABI_RESERVE(1)@168,
	 * fib6_nh[]@176; nhc_dev first in fib6_nh -> dev@176. fib6_dst is the first
	 * rt6key after fib6_metrics@56 -> @64 (no gc_link, same head as 5.10). */
	.fib6_info_nh = 160,
	.fib6_info_fib6_nh = 176,
	.fib6_info_fib6_dst = 64,
	/* struct fib_rule layout identical to 5.10. */
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* 6.12 (android16-6.12). fib6_info inserted `struct hlist_node gc_link`
 * (16 B) after `expires`, shifting nh@176 and fib6_nh[]@192.
 * fib_info gained a `pfsrc_removed` bool in existing padding, so nh stays @104. */
static const struct vpnhide_offsets vpnhide_off_6_12 = {
	.skb_len = 112,
	/* 6.12 reorganised struct net_device into cacheline groups (TX/TXRX/RX
	 * read-mostly), so `name` is no longer first — offsetof = 296 (derived by
	 * compiling offsetof(struct net_device, name) against the gki_defconfig
	 * 6.12 headers). Every other version keeps name@0. */
	.netdev_name = 296,
	.socket_sk = 24,
	.sock_net = 48,
	.seqfile_buf = 0,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev = 24,
	.in_device_dev = 0,
	/* Confirmed by BTF on Cuttlefish 6.12.74 and by inet6_fill_ifaddr's
	 * load instruction on the 6.12.89 QEMU reference Image. */
	.inet6_ifaddr_idev = 184,
	.inet6_dev_dev = 0,
	.addr_fill_argno = 3,
	.fib_info_fib_nhs = 96,
	.fib_info_nh = 104,
	.fib_info_fib_nh = 128,
	.fib_dump_fi_arg = 4,
	.fib_dump_fi_via_fri = 1,
	/* fib6_info + gc_link(16) before fib6_metrics -> nh@176, fib6_nh[]@192.
	 * The same gc_link shifts fib6_metrics@72 and fib6_dst@80 (vs @64 elsewhere). */
	.fib6_info_nh = 176,
	.fib6_info_fib6_nh = 192,
	.fib6_info_fib6_dst = 80,
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* 5.10 (android12-5.10) — QEMU-validated. (5.15 has a different fib6_info
 * and gets its own table below.) */
static const struct vpnhide_offsets vpnhide_off_5_x = {
	.skb_len = 112, /* GKI 5.10 has CONFIG_NF_CONNTRACK=y: _nfct@104,
			 * len@112. Reading 104 trims netlink dumps to garbage and
			 * drops non-VPN rows alongside vpn0. */
	.netdev_name = 0,
	.socket_sk = 24,
	.sock_net = 48,
	.seqfile_buf = 0,
	.seqfile_size = 8,
	.seqfile_count = 24,
	/* in_ifaddr: hash(16)+ifa_next(8) -> ifa_dev@24; in_device.dev@0. */
	.in_ifaddr_ifa_dev = 24,
	.in_device_dev = 0,
	/* In GKI 5.10 and 5.15, dad_work starts at 80 and occupies 136
	 * bytes including Android KABI reserves. Verified by abi-probe.c
	 * on all four branches. Test RTM_GETADDR directly: getifaddrs can
	 * drop the IPv6 row when the link is missing even with a bad offset. */
	.inet6_ifaddr_idev = 216,
	.inet6_dev_dev = 0,
	.addr_fill_argno = 3,
	/* android12-5.10 fib_info (LP64, no ifdefs before fib_nh[]): fib_nhs@96,
	 * nh@104, fib_nh[]@128; nhc_dev is first in fib_nh -> +128. */
	.fib_info_fib_nhs = 96,
	.fib_info_nh = 104,
	.fib_info_fib_nh = 128,
	/* 5.6+ fib_dump_info(skb, portid, seq, event, fib_rt_info *fri, flags):
	 * fi = fri->fi, so arg index 4, dereffed through fri. */
	.fib_dump_fi_arg = 4,
	.fib_dump_fi_via_fri = 1,
	/* android12-5.10 fib6_info (LP64; rt6key=20, ANDROID_KABI_RESERVE=8):
	 * nh@152, fib6_nh[]@168; nhc_dev first in fib6_nh -> +168. fib6_dst is the
	 * first rt6key after fib6_metrics@56 -> @64. */
	.fib6_info_nh = 152,
	.fib6_info_fib6_nh = 168,
	.fib6_info_fib6_dst = 64,
	/* android12-5.10 struct fib_rule (LP64). */
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* 5.15 (android13-5.15, derived from source + QEMU-validated). Identical to
 * 5.10 EXCEPT struct fib6_info gained offload/offload_failed fields (same
 * shape as 6.1), pushing nh@160 and fib6_nh[]@176 (5.10 is 152/168). This is
 * why 5.15 can't share the 5.10 table — its IPv6 route-dump dev would be
 * misread. Everything else (idev@216, fib_info 96/104/128, fib_dump via
 * fib_rt_info*@arg4, fib_rule) matches 5.10. */
static const struct vpnhide_offsets vpnhide_off_5_15 = {
	.skb_len = 112, /* GKI 5.15 has CONFIG_NF_CONNTRACK=y: _nfct@104,
			 * len@112. Same rollback requirement as 5.10. */
	.netdev_name = 0,
	.socket_sk = 24,
	.sock_net = 48,
	.seqfile_buf = 0,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev = 24,
	.in_device_dev = 0,
	.inet6_ifaddr_idev = 216,
	.inet6_dev_dev = 0,
	.addr_fill_argno = 3,
	.fib_info_fib_nhs = 96,
	.fib_info_nh = 104,
	.fib_info_fib_nh = 128,
	.fib_dump_fi_arg = 4,
	.fib_dump_fi_via_fri = 1,
	/* fib6_info with offload/offload_failed (cf. 6.1): nh@160, fib6_nh[]@176.
	 * The offload fields are after the rt6keys, so fib6_dst stays @64. */
	.fib6_info_nh = 160,
	.fib6_info_fib6_nh = 176,
	.fib6_info_fib6_dst = 64,
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* 5.4 (android11-5.4 AOSP common gki_defconfig + QEMU-validated).
 * Mostly identical to 5.10, with two version-specific differences:
 *   - fib_dump_info still uses the legacy <5.6 prototype (fib_info* passed
 *     directly at arg 9, 11 args) — not the fib_rt_info* form 5.10 has.
 *   - struct fib6_info has no ANDROID_KABI_RESERVE before fib6_nh[] here, so
 *     fib6_nh[]@160 (vs 5.10's 168).
 */
static const struct vpnhide_offsets vpnhide_off_5_4 = {
	.skb_len = 112, /* modern sk_buff head + _nfct (CONFIG_NF_CONNTRACK) ->
			 * len@112 in the android11-5.4 reference config. A
			 * conntrack-less vendor config would instead use @104. */
	.netdev_name = 0,
	.socket_sk = 24,
	.sock_net = 48,
	.seqfile_buf = 0,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev = 24, /* hash(16)+ifa_next(8) — same as 5.10 */
	.in_device_dev = 0,
	/* gki_defconfig's workqueue/debug layout puts idev after dad_work @216. */
	.inet6_ifaddr_idev = 216,
	.inet6_dev_dev = 0,
	.addr_fill_argno = 3,
	/* fib_info identical to 5.10: fib_nhs@96, nh@104, fib_nh[]@128. */
	.fib_info_fib_nhs = 96,
	.fib_info_nh = 104,
	.fib_info_fib_nh = 128,
	/* legacy fib_dump_info(skb,...,tos, struct fib_info *fi, flags): fi@arg9,
	 * passed directly (not via fib_rt_info). */
	.fib_dump_fi_arg = 9,
	.fib_dump_fi_via_fri = 0,
	/* fib6_info: rt6key=20, NO KABI reserve -> nh@152, fib6_nh[]@160. fib6_dst
	 * is the first rt6key after fib6_metrics@56 -> @64 (head identical to 5.10);
	 * QEMU-validated on the legacy 5.4 image (kpm-qemu-legacy). */
	.fib6_info_nh = 152,
	.fib6_info_fib6_nh = 160,
	.fib6_info_fib6_dst = 64,
	/* struct fib_rule layout identical to 5.10. */
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* OnePlus SM8350, 5.4.254 (21e927b4). Scheduler Assist adds ux_work to
 * work_struct, growing inet6_ifaddr.dad_work by eight bytes. The socket,
 * packet, IPv4, route and rule offsets match the Android 5.4 reference. */
static const struct vpnhide_offsets vpnhide_off_5_4_ux = {
	.skb_len = 112,
	.socket_sk = 24,
	.sock_net = 48,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev = 24,
	.inet6_ifaddr_idev = 224,
	.addr_fill_argno = 3,
	.fib_info_fib_nhs = 96,
	.fib_info_nh = 104,
	.fib_info_fib_nh = 128,
	.fib_dump_fi_arg = 9,
	.fib6_info_nh = 152,
	.fib6_info_fib6_nh = 160,
	.fib6_info_fib6_dst = 64,
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* 4.19 (AOSP common android-4.19-q cuttlefish_defconfig + QEMU-validated).
 * Pre-nexthop
 * kernel: fib_info/fib6_info have NO `struct nexthop *nh` field (so the nh
 * guards in dev_from_fib*_info skip), and fib_dump_info uses the legacy <5.6
 * prototype (fib_info* directly at arg 9). Unlike 4.14 it already has the
 * struct fib6_info IPv6 route model (4.14 still uses rt6_info).
 */
static const struct vpnhide_offsets vpnhide_off_4_19 = {
	/* The Android Cuttlefish reference config puts sk_buff.len at 120. A wrong
	 * value trims netlink dumps
	 * back to a pointer field and can make getifaddrs() look completely empty. */
	.skb_len = 120,
	.netdev_name = 0,
	.socket_sk = 32,
	.sock_net = 48,
	.seqfile_buf = 0,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev = 24,
	.in_device_dev = 0,
	.inet6_ifaddr_idev =
		168, /* rt_priority present, post-4.15 timer_list */
	.inet6_dev_dev = 0,
	.addr_fill_argno = 6,
	/* fib_info: fib_nhs@80, rcu@88, fib_nh[]@104; fib_nh.nh_dev is first ->
	 * dev = *(fi+104). No nexthop objects (fib_info_nh = 0). */
	.fib_info_fib_nhs = 80,
	.fib_info_nh = 0,
	.fib_info_fib_nh = 104,
	.fib_dump_fi_arg = 9, /* legacy prototype: fib_info* at arg 9 */
	.fib_dump_fi_via_fri = 0,
	/* fib6_info (no nexthop objects): fib6_nh embedded (not fib_nh_common),
	 * nh_dev is the 2nd field (@+16 after in6_addr nh_gw). With
	 * CONFIG_IPV6_ROUTER_PREF (Android-common) fib6_nh@160 -> nh_dev@176.
	 * (Without ROUTER_PREF it would be @168 — config-sensitive.) */
	.fib6_info_nh = 0,
	.fib6_info_fib6_nh = 176,
	/* 4.19 fib6_info: list_head fib6_siblings (16, no union) then nsiblings/
	 * ref/expires/metrics -> fib6_dst, the first rt6key, lands @64 (same as 5.4/
	 * 5.10). QEMU-validated on the legacy 4.19 image. */
	.fib6_info_fib6_dst = 64,
	/* struct fib_rule layout identical to 5.4/5.10. */
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* Android 4.19 with the nexthop and fib_rt_info backports. Measured on
 * LineageOS mt6785 f97aad3ac380. This keeps the six-argument address
 * fillers and 4.x socket, but neither the AOSP 4.19 FIB nor its skb layout.
 * The patch level alone cannot distinguish these kernels.
 */
static const struct vpnhide_offsets vpnhide_off_4_19_backport = {
	.skb_len = 128,
	.netdev_name = 0,
	.socket_sk = 32,
	.sock_net = 48,
	.seqfile_buf = 0,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev = 24,
	.in_device_dev = 0,
	.inet6_ifaddr_idev = 216,
	.inet6_dev_dev = 0,
	.addr_fill_argno = 6,
	.fib_info_fib_nhs = 96,
	.fib_info_nh = 104,
	.fib_info_fib_nh = 128,
	.fib_dump_fi_arg = 4,
	.fib_dump_fi_via_fri = 1,
	.fib6_info_nh = 152,
	.fib6_info_fib6_nh = 160,
	.fib6_info_fib6_dst = 64,
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* 4.14 (AOSP common android-4.14-q cuttlefish_defconfig + QEMU-validated).
 * fib_dump_info uses the legacy
 * <5.6 prototype (fi at arg 9), there are no nexthop objects, and IPv6 still
 * uses struct rt6_info (not fib6_info) — so the IPv6 dev comes from the
 * embedded dst_entry (rt6_via_dst) rather than a fib6_nh walk.
 */
static const struct vpnhide_offsets vpnhide_off_4_14 = {
	.skb_len = 120,
	.netdev_name = 0,
	.socket_sk = 32,
	.sock_net = 48,
	.seqfile_buf = 0,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev =
		24, /* in_ifaddr: hash(16)+ifa_next(8) — same as 5.x */
	.in_device_dev = 0,
	.inet6_ifaddr_idev =
		168, /* no rt_priority (-4) but timer_list has `data` (+8) -> 168 */
	.inet6_dev_dev = 0,
	.addr_fill_argno = 6,
	/* fib_info: fib_nhs@80, rcu@88, fib_nh[]@104 (fib_weight, if
	 * CONFIG_IP_ROUTE_MULTIPATH, fills the pad slot @84 so fib_nh stays @104);
	 * fib_nh.nh_dev is first. No nexthop objects. */
	.fib_info_fib_nhs = 80,
	.fib_info_nh = 0,
	.fib_info_fib_nh = 104,
	.fib_dump_fi_arg = 9, /* legacy prototype: fib_info* at arg 9 */
	.fib_dump_fi_via_fri = 0,
	/* IPv6: rt6_fill_node(rt6_info*). rt6_info begins with struct dst_entry,
	 * whose first member is net_device *dev -> dev = *(rt + 0). */
	.fib6_info_nh = 0,
	.fib6_info_fib6_nh = 0,
	.rt6_via_dst = 1,
	.rt6_dst_dev = 0,
	/* rt6_info.rt6i_dst (rt6key) is ____cacheline_aligned_in_smp: dst_entry is
	 * 160B (config-independent — the __pads keep it constant), the rt6_info
	 * prefix runs to +220, rounded up to a cacheline -> @256 (same for 64- or
	 * 128-byte lines). QEMU-validated on the legacy 4.14 image. */
	.rt6_dst = 256,
	/* struct fib_rule layout matches 5.10; the symbol is fib_nl_fill_rule
	 * .isra.N under gcc — the fuzzy resolver finds it. */
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* MiCode camellian-t-oss f4e416ae, 4.14.186. NET_RX_BATCH_SOLUTION
 * adds a separate list_head to sk_buff and BRIDGE_NETFILTER adds a
 * pointer. CFI adds a callback to the timer in inet6_ifaddr.dad_work.
 * The route and rule structures still use the 4.14 ABI. */
static const struct vpnhide_offsets vpnhide_off_4_14_mtk = {
	.skb_len = 144,
	.socket_sk = 32,
	.sock_net = 48,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev = 24,
	.inet6_ifaddr_idev = 176,
	.addr_fill_argno = 6,
	.fib_info_fib_nhs = 80,
	.fib_info_fib_nh = 104,
	.fib_dump_fi_arg = 9,
	.rt6_via_dst = 1,
	.rt6_dst = 256,
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* 4.9 (AOSP common android-4.9-q cuttlefish_defconfig + QEMU-validated).
 * The route/ioctl ABIs match the 4.14 table, but the older delayed_work layout
 * moves inet6_ifaddr.idev to 184. Keep this separate: using the 4.14 offset
 * makes RTM_GETADDR dereference unrelated state on 4.9. */
static const struct vpnhide_offsets vpnhide_off_4_9 = {
	.skb_len = 120,
	.netdev_name = 0,
	.socket_sk = 32,
	.sock_net = 48,
	.seqfile_buf = 0,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev = 24,
	.in_device_dev = 0,
	.inet6_ifaddr_idev = 184,
	.inet6_dev_dev = 0,
	.addr_fill_argno = 6,
	.fib_info_fib_nhs = 80,
	.fib_info_nh = 0,
	.fib_info_fib_nh = 104,
	.fib_dump_fi_arg = 9,
	.fib_dump_fi_via_fri = 0,
	.fib6_info_nh = 0,
	.fib6_info_fib6_nh = 0,
	.rt6_via_dst = 1,
	/* Android 4.9 starts dst_entry with rcu_head + child; dev follows at +24.
	 * Android 4.14 moved dev to the first field, hence its separate +0 value. */
	.rt6_dst_dev = 24,
	.rt6_dst = 256,
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/* Android 4.4-p (875c0cc8). Both inet6_fill_ifaddr and
 * inet6_ifa_finish_destroy use idev at 192, eight bytes past 4.9. */
static const struct vpnhide_offsets vpnhide_off_4_4 = {
	.skb_len = 120,
	.socket_sk = 32,
	.sock_net = 48,
	.seqfile_size = 8,
	.seqfile_count = 24,
	.in_ifaddr_ifa_dev = 24,
	.inet6_ifaddr_idev = 192,
	.addr_fill_argno = 6,
	.fib_info_fib_nhs = 80,
	.fib_info_fib_nh = 104,
	.fib_dump_fi_arg = 9,
	.rt6_via_dst = 1,
	.rt6_dst_dev = 24,
	.rt6_dst = 256,
	.fib_rule_table = 36,
	.fib_rule_iifname = 88,
	.fib_rule_oifname = 104,
	.fib_rule_uid_start = 120,
	.fib_rule_uid_end = 124,
};

/*
 * Select the offset table for the running kernel. Returns NULL for an
 * unsupported version — the caller MUST refuse to install hooks then
 * rather than selecting an unverified layout.
 */
static inline const struct vpnhide_offsets *
vpnhide_select_offsets(unsigned int kver, unsigned long (*lookup)(const char *))
{
	if (VPNHIDE_KVER_FAMILY(kver, 6, 12))
		return &vpnhide_off_6_12;
	if (VPNHIDE_KVER_FAMILY(kver, 6, 1) || VPNHIDE_KVER_FAMILY(kver, 6, 6))
		return &vpnhide_off_6_1;
	if (VPNHIDE_KVER_FAMILY(kver, 5, 15))
		return &vpnhide_off_5_15;
	if (VPNHIDE_KVER_FAMILY(kver, 5, 10))
		return &vpnhide_off_5_x;
	if (VPNHIDE_KVER_FAMILY(kver, 5, 4)) {
		if (lookup("is_uxwork") && lookup("system_ux_wq"))
			return &vpnhide_off_5_4_ux;
		return &vpnhide_off_5_4;
	}
	if (VPNHIDE_KVER_FAMILY(kver, 4, 19)) {
		int v4 = !!lookup("fib_nh_common_init");
		int v6 = !!lookup("fib6_nh_init");

		if (!v4 && !v6)
			return &vpnhide_off_4_19;
		/* A partial backport cannot identify the calling convention
		 * of fib_dump_info. In particular, never treat a table ID as
		 * the address of a fib_rt_info. */
		if (v4 && v6 && lookup("fib_dump_info_fnhe") &&
		    lookup("copy_from_kernel_nofault"))
			return &vpnhide_off_4_19_backport;
		return 0;
	}
	if (VPNHIDE_KVER_FAMILY(kver, 4, 14)) {
		if (kver == VPNHIDE_KVER(4, 14, 186) &&
		    lookup("netif_rx_list_ni") && lookup("rtnl_get_btrace") &&
		    lookup("__cfi_check") && lookup("nf_ct_get_tuple"))
			return &vpnhide_off_4_14_mtk;
		return &vpnhide_off_4_14;
	}
	if (VPNHIDE_KVER_FAMILY(kver, 4, 9))
		return &vpnhide_off_4_9;
	if (VPNHIDE_KVER_FAMILY(kver, 4, 4))
		return &vpnhide_off_4_4;
	return 0; /* never guess a layout for an unvalidated minor family */
}

static inline const struct vpnhide_vfs_offsets *
vpnhide_select_vfs_offsets(unsigned int kver)
{
	if (VPNHIDE_KVER_FAMILY(kver, 6, 12))
		return &vpnhide_vfs_off_6_12;
	if (VPNHIDE_KVER_FAMILY(kver, 6, 6))
		return &vpnhide_vfs_off_6_6;
	/* Caller has already checked that the network layout is supported. */
	return &vpnhide_vfs_off_through_6_1;
}

#endif /* VPNHIDE_KVER_OFFSETS_H */
