@JvmInline
value class A(val b: B)
         // ^ K14025 two-class-cycle

@JvmInline
value class B(val a: A)
         // ^ K14025 two-class-cycle
