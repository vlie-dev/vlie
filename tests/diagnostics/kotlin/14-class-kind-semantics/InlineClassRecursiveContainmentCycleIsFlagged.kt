//! verdict: kotlinc 2.4.20 reject h=477dfa82df314bbb VALUE_CLASS_CANNOT_BE_RECURSIVE@2:24 VALUE_CLASS_CANNOT_BE_RECURSIVE@5:23 VALUE_CLASS_CANNOT_BE_RECURSIVE@9:22
inline class R1(val x: R1)
//~^ K14025

inline class A(val b: B)
//~^ K14025

@JvmInline
value class B(val a: A)
//~^ K14025
