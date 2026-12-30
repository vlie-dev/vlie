//! tests: J27015 restricted-name-as-a-type
//! release: 9
//! verdict: javac 27.0.1.1 accept h=329df44d30a03780 compiler.warn.restricted.type.not.allowed@5:11 compiler.warn.restricted.type.not.allowed@7:5 compiler.warn.restricted.type.not.allowed@9:5 compiler.warn.restricted.type.not.allowed@11:13 compiler.warn.restricted.type.not.allowed@13:24 compiler.warn.restricted.type.not.allowed@17:15
class Names {
    class var {}
    //~^ J27015 restricted-name-as-a-type
    var field;
    //~^ J27015 restricted-name-as-a-type
    var make() {
    //~^ J27015 restricted-name-as-a-type
        var local = new var();
        //~^ J27015 restricted-name-as-a-type
        java.util.List<var> list = null;
        //~^ J27015 restricted-name-as-a-type
        return local;
    }
    void take(var value) {}
    //~^ J27015 restricted-name-as-a-type
}
