// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// The call doesn't resolve, so the branch completes and leaves `x` unassigned.
fun branch(c: Boolean) {
    val x: Int
    if (c) x = 1 else missingCall() //~ K06004
    println(x) //~ K21001 unresolved-call-in-branch
}
