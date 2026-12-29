//! verdict: kotlinc 2.4.20 reject h=878e7be2312c426d EXTERNAL_DECLARATION_CANNOT_HAVE_BODY@2:1
external fun block() {} //~ K02021 continues-after-body
fun ok(): Int = 1
