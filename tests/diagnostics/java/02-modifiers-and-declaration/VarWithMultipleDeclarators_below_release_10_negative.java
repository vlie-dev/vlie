//! tests: J02001 var-type-name-below-release-10
//! release: 9
//! verdict: javac 27.0.1.1 accept h=69c810da48e4dc8c compiler.warn.restricted.type.not.allowed@4:7 compiler.warn.restricted.type.not.allowed@9:13 compiler.warn.restricted.type.not.allowed@11:18
class var {}
//~^ J27015 type-declared-with-restricted-name

class C {
    void m() {
        var first = new var(), second = first;
        //~^ J27015 restricted-name-as-a-type
        for (var each = first, other = second; each != other; each = other) {
            //~^ J27015 restricted-name-as-a-type
        }
    }
}
