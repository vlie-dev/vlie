//! tests: K13013 final-class
//! tests: K13016 nullable
//! tests: K13013 open-class
//! verdict: kotlinc 2.5.0 reject h=5881eac41b103991 FINAL_SUPERTYPE@9:17 SUPERTYPE_NOT_INITIALIZED@9:17 NULLABLE_SUPERTYPE@9:22 SUPERTYPE_NOT_INITIALIZED@13:18 NULLABLE_SUPERTYPE@13:22
class Final

open class Base

class Derived : Final?
//~^ K13013 final-class
//~^^ K13016 nullable

class Extended : Base? //~ K13013 open-class
