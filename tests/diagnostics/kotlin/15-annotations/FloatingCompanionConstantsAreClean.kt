//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

annotation class Floating(val a: Float, val b: Double, val c: Double)

@Floating(Float.NaN, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY)
class Values

const val smallest = Float.MIN_VALUE
const val largest = Double.MAX_VALUE
