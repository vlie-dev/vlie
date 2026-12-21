//! verdict: javac 25.0.5 reject h=723e1dec23e7fc27 compiler.err.try.without.catch.finally.or.resource.decls@2:26
class Foo { void baz() { try { System.out.println(); } } }
                      // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J01068 no-catch-finally-or-resources
