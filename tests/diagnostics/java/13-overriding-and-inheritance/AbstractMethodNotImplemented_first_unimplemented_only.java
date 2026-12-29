//! tests: J13008 first-unimplemented-only
//! tests: J13008 own-abstract-method
//! tests: J13008 local-class
//! tests: J13008 record
//! tests: J13008 enum-without-constant-bodies
//! verdict: javac 27.0.1.1 reject h=fa153c71dc3b34fe compiler.err.does.not.override.abstract@15:1 compiler.err.does.not.override.abstract@18:1 compiler.err.does.not.override.abstract@23:1 compiler.err.does.not.override.abstract@26:1 compiler.err.does.not.override.abstract@33:9
// javac reports one method per class, the first it finds: the class's own
// methods, then its superclass's, then each interface's, each type's last
// declared first.
interface Shape {
    double area();
    double perimeter();
}

class Square implements Shape {}
//~^ J13008 first-unimplemented-only

class Declares {
    abstract void draw();
}
//~^^^ J13008 own-abstract-method

record Point(int x) implements Runnable {}
//~^ J13008 record

enum Mode implements Runnable {
    ON
}
//~^^^ J13008 enum-without-constant-bodies

class Uses {
    void m() {
        class Task implements Runnable {}
//~^ J13008 local-class
    }
}
