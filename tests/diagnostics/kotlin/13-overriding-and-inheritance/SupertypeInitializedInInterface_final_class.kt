//! tests: K13002 final-class
//! tests: K13016 initialized-in-interface
//! verdict: kotlinc 2.5.0 reject h=d518943c57502bac FINAL_SUPERTYPE@6:21 INTERFACE_WITH_SUPERCLASS@6:21 SUPERTYPE_INITIALIZED_IN_INTERFACE@6:21
class Final

interface Derived : Final()
//~^ K13002 final-class
//~^^ K13016 initialized-in-interface
