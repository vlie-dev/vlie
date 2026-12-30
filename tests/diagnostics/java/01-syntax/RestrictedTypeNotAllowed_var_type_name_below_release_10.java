//! tests: J01087 var-type-name-below-release-10
//! release: 9
//! verdict: javac 27.0.1.1 accept h=7a66e10eda84ffec compiler.warn.restricted.type.not.allowed@4:7 compiler.warn.restricted.type.not.allowed@9:15 compiler.warn.restricted.type.not.allowed@11:13
class var {}
//~^ J27015 type-declared-with-restricted-name

class C {
    void m() {
        var[] all = null;
        //~^ J27015 restricted-name-as-a-type
        var each[] = all;
        //~^ J27015 restricted-name-as-a-type
    }
}
