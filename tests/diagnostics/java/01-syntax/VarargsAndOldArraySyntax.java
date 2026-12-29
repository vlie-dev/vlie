//! verdict: javac 27.0.1.1 reject h=01db3dba54d30777 compiler.err.varargs.and.old.array.syntax@3:25
class Params {
    void f(int... values[]) {}
//~^ J01084 brackets-after-a-varargs-name
}
