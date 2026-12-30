//! language-version: 2.1
//! kotlin-compiler: 2.1.21
//! expect: none
//! verdict: kotlinc 2.1.21 accept h=34e39bd37b1776e5
typealias Action = suspend suspend () -> Unit
