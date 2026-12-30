//! tests: K13005 abstract-member-suppressed-by-kotlinc-file-name
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c97c1de295b30075
@file:Suppress("abstract_member_not_implemented")

interface Contract {
    fun required(): Int
}

class FileSuppressed : Contract
