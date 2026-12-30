//! tests: J08031 type-variable-shadows-inherited-member-type
//! verdict: javac 27.0.1.1 reject h=10af2fab02cbf579 compiler.err.type.found.req(compiler.misc.type.parameter,-)@11:20
// A class's type variable shadows a member type the class inherits.
class Base {}

class Holder {
    static class T<X> {}
}

class Inherits<T extends Base> extends Holder {
    void inherited(T<String> value) {}
    //~^ J08031 type-variable-shadows-inherited-member-type
}
