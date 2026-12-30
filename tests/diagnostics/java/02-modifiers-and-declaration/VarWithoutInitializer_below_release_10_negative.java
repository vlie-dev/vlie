//! tests: J02002 var-type-name-below-release-10
//! release: 9
//! verdict: javac 27.0.1.1 accept h=73fbc0f09e9e7f95 compiler.warn.restricted.type.not.allowed@4:7 compiler.warn.restricted.type.not.allowed@9:13
class var {}
//~^ J27015 type-declared-with-restricted-name

class C {
    void m() {
        var x;
        //~^ J27015 restricted-name-as-a-type
    }
}
