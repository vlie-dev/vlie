//! tests: J13008 unresolved-supertype
//! verdict: javac 27.0.1.1 reject h=1925615b86827f0f compiler.err.does.not.override.abstract@4:1 compiler.err.cant.resolve(-,kindname.class)@4:17
interface Task { void run(); }
class T extends Missing implements Task {} //~ J06007
