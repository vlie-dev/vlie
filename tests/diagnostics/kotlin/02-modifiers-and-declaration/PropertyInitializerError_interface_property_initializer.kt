//! verdict: kotlinc 2.4.20 reject h=bf61f3dc5db367cd PROPERTY_INITIALIZER_IN_INTERFACE@3:18
interface Contract {
    val x: Int = 1 //~ K02027 interface-property-initializer
}
