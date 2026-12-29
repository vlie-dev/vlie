//! verdict: javac 27.0.1.1 reject h=7d330c9b2c0a8db5 compiler.err.cant.resolve.args(-,kindname.method)@5:45 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@6:33 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@9:34 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@12:42
class Use {
    void use() {
        enum Level {
            LOW, HIGH { int rank() { return missingInConstant(); } }; //~ J06005
            int rank() { return missingInEnum(); } //~ J06005
        }
        record Point(int x) {
            int twice() { return missingInRecord(); } //~ J06005
        }
        interface Shape {
            default int sides() { return missingInInterface(); } //~ J06005
        }
    }
}
