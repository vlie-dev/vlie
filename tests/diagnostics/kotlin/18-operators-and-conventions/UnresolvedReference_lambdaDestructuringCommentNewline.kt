//! tests: K06004 lambda-destructuring-comment-newline
//! verdict: kotlinc 2.5.0 reject h=aae95d03a6b43903 COMPONENT_FUNCTION_MISSING@8:18 COMPONENT_FUNCTION_MISSING@8:18
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Box

fun f(xs: List<Box>) {
    xs.forEach { (a: /* c */ Int, b: //~ K06004
        //~^ K06004
        String) -> a }
}
