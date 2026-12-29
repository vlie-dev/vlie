//! verdict: javac 27.0.1.1 reject h=01ba9ea26ff0e2ee compiler.err.expected2@3:18 compiler.err.expected@3:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@3:24 compiler.err.expected@3:25
import java.util.List;
class C { List<? @Foo> x; }
              // ^ J01062 annotation-after-question-mark
