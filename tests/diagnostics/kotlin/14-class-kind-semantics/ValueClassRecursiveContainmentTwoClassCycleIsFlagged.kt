@JvmInline
value class A(val b: B)
         // ^ K14025

@JvmInline
value class B(val a: A)
         // ^ K14025
