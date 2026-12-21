//! tests: J01098 semicolon-before-import-below-release-21
//! release: 17
//! verdict: javac 25.0.5 accept h=fa94ab4973da6a90 compiler.warn.extraneous.semicolon@4:23
import java.util.List;;
//~^ J01098 semicolon-before-import-below-release-21
import java.util.Map;

class Imports {
    List<Map<String, String>> rows;
}
