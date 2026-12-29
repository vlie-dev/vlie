//! verdict: javac 27.0.1.1 reject h=143ecf857f39ed1f compiler.err.static.imp.only.classes.and.interfaces@2:1 compiler.err.expected@2:14
import static 123;
          // ^ J01016 number-in-static-import
class Foo { }
