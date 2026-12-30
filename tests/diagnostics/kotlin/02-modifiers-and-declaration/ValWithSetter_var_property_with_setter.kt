//! verdict: kotlinc 2.5.0 accept h=d6ad91e5fb36b831
//! tests: K02012 var-property-with-setter
//! expect: none
class Holder {
    var x: Int = 1
        set(v) { field = v }
}
