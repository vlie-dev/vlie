//! verdict: kotlinc 2.4.20 accept h=c611ec75bbce746a
//! tests: K09018 kotlinc-name-for-file
//! expect: none
@file:Suppress("REDUNDANT_PROJECTION")

class Consumer<in T>

fun first(): Consumer<in String>? = null

fun second(): Consumer<in String>? = null
