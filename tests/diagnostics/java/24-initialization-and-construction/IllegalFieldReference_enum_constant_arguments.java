//! tests: J24001 enum-constant-argument-reads-later-field
//! tests: J24001 enum-constant-argument-reads-later-field-qualified
//! verdict: javac 27.0.1.1 reject h=b5dad993e6378da6 compiler.err.illegal.forward.ref@8:9 compiler.err.illegal.forward.ref@10:14 compiler.err.illegal.forward.ref@12:10
// A constant is a static field its enum initializes before every other
// static field, so its arguments may not read a later one by its simple
// name, nor by a qualified name unless it is a constant variable.
enum Level {
    LOW(COUNT),
//      ^^^^^ J24001 enum-constant-argument-reads-later-field
    MID(Level.COUNT),
//      ^^^^^^^^^^^ J24001 enum-constant-argument-reads-later-field-qualified
    HIGH(LIMIT),
//       ^^^^^ J24001 enum-constant-argument-reads-later-field
    TOP(LOW.ordinal());

    static final int LIMIT = 3;
    static int COUNT = 1;

    Level(int value) { }
}
