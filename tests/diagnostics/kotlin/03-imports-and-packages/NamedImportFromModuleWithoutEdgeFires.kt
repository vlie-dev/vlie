//! verdict: kotlinc 2.4.20 reject h=30a227a377f0cd1a UNRESOLVED_IMPORT@13:8
// ===== file: lib/Sheet.kt =====
// MODULE: lib ->
package lib

class Sheet

fun Sheet.shown(): Int = 1
// ===== file: app/Use.kt =====
// MODULE: app ->
// A module with no edge to another can't import what it declares.
package app

import lib.shown //~ K03001 function-of-a-module-without-an-edge
