//! verdict: kotlinc 2.4.20 reject h=6317762dee60f5dc SYNTAX@2:15
class Plain { A } //~ K01024 entry-outside-enum

enum class Entries { A, B; fun size(): Int = 2 }
