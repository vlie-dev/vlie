//! tests: K11003 stdlib-default-with-wrong-type
//! verdict: kotlinc 2.4.20 reject h=1d57e8e423fc6040 NONE_APPLICABLE@5:25
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun wrongType() = "abc".split(1) //~ K11003
