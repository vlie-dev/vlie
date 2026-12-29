//! tests: J33061 unknown-dependencies
//! workspace-classpath: incomplete
//! compilation: J33061
//! verdict: javac 27.0.1.1 reject h=83afc4041b8a2619 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:29
class IncompleteClasspath { UnknownDependency value; }
