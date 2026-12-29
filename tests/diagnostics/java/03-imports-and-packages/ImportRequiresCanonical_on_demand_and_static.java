//! verdict: javac 27.0.1.1 reject h=2a5966c3ac232d67 compiler.err.import.requires.canonical@2:25 compiler.err.import.requires.canonical@4:32
import java.util.HashMap.Entry.*;
//~^ J03005 on-demand-import-through-inheriting-type
import static java.util.HashMap.Entry.comparingByKey;
//~^ J03005 static-import-owner-through-inheriting-type
class Checks {
    Object c = comparingByKey();
}
