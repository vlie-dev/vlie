//! verdict: javac 25.0.5 reject h=4d252d3185913aaf compiler.err.try.without.catch.finally.or.resource.decls@2:26
class Foo { void bar() { try { int x = 1; } } }
                      // ^^^^^^^^^^^^^^^^^^ J01068 no-catch-finally-or-resources
