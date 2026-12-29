//! tests: J06007 unknown-supertype
//! verdict: javac 27.0.1.1 reject h=36355a52ade1b55b compiler.err.cant.resolve(-,kindname.class)@3:22 compiler.err.cant.resolve(-,kindname.class)@7:25 compiler.err.cant.resolve(-,kindname.class)@11:23
class Widget extends MissingBase implements java.io.Serializable {
                  // ^^^^^^^^^^^ J06007 unknown-supertype
}

interface Shape extends MissingShape {
                     // ^^^^^^^^^^^^ J06007 unknown-supertype
}

enum Color implements MissingColor {
                   // ^^^^^^^^^^^^ J06007 unknown-supertype
    RED
}
