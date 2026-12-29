//! tests: J03005 member-type-inherited-from-class-file-supertype
//! verdict: javac 27.0.1.1 reject h=2ad1e5c84d3542d0 compiler.err.import.requires.canonical@3:25
import java.util.HashMap.Entry; //~ J50001
//~^ J03005 member-type-inherited-from-class-file-supertype
class Checks {
}
