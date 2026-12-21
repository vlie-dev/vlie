//! tests: J33002 no-warning
//! xlint: rawtypes
//! options: -Werror
//! expect: none
//! verdict: javac 25.0.5 accept h=6866fe521bdaad20
import java.util.List;

class WarningsWithWerrorClean {
    List<String> l;
}
