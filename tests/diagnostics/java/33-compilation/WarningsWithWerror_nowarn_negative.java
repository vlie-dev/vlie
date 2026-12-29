//! tests: J33002 a-lint-warning-and-no-error
//! expect: none
//! xlint: rawtypes cast
//! options: -Werror -nowarn
//! verdict: javac 27.0.1.1 accept h=5d2c8700531547d7
// Under `-nowarn` javac's `Log` drops every warning that isn't mandatory,
// and `-Werror` counts only the warnings it writes, so a raw type and a
// redundant cast fail nothing.
import java.util.List;

class WarningsWithWerror {
    List l;

    String s(String t) {
        return (String) t;
    }
}
