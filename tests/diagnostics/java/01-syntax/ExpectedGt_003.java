//! verdict: javac 27.0.1.1 reject h=54c9feb1a8a70ceb compiler.err.expected@2:10 compiler.err.class.method.or.field.expected@2:21
class C<T x = null; }
      // ^ J01026 unclosed-type-parameters
                 // ^ J01027
