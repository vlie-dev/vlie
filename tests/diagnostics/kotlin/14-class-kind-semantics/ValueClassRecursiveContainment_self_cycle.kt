@JvmInline
value class A(val a: A)
         // ^ K14025 self-cycle
