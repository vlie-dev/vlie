//! tests: K06001 imported-package-type-alias
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0a13ce92b348a104
// ===== file: model/Record.kt =====
package model

class Record(val number: Int)
typealias Entry = Record
// ===== file: api/Use.kt =====
package api

import model.Entry

fun entryNumber(entry: Entry): Int = entry.number
// ===== after edit =====
package api

import model.Entry

fun entryNumber(entry: Entry): Int = entry.number + 100
