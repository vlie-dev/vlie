//! verdict: kotlinc 2.4.20 reject h=2ccffe52e4ca810a WRONG_MODIFIER_TARGET@6:25 WRONG_MODIFIER_TARGET@7:29
//! tests: K09007 star-projection
//! tests: K09018 star-projection
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun conflicting(p: List<in *>) {} //~ K02011
fun repeating(p: Comparable<in *>) {} //~ K02011
fun plain(p: List<*>, q: Comparable<*>) {}
