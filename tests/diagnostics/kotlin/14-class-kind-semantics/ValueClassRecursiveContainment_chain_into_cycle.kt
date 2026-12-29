@JvmInline
value class C(val a: A) //~ K14025 chain-into-cycle
@JvmInline
value class A(val b: B) //~ K14025 chain-into-cycle
@JvmInline
value class B(val a: A) //~ K14025 chain-into-cycle
