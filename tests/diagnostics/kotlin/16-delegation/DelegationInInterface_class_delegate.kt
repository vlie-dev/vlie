//! tests: K16001 in-interface
//! tests: K16002 class-delegate
//! verdict: kotlinc 2.5.0 reject h=32d850128d03cb03 DELEGATION_IN_INTERFACE@8:21 DELEGATION_NOT_TO_INTERFACE@8:21 INTERFACE_WITH_SUPERCLASS@8:21
open class Base

val base = Base()

interface Derived : Base by base
//~^ K16001 in-interface
//~^^ K16002 class-delegate
