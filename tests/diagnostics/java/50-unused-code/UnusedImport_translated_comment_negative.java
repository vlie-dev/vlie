//! tests: J50001 import-used-in-comment
//! expect: none
//! verdict: javac 27.0.1.1 accept h=52ab7e53b005d527
import java.util.List;
import java.util.Map;
import java.util.Set;
/** See {@link \u004cist}, {@link M\u200Bap}, and {@link S​et}. */
class UnusedImport_translated_comment_negative {}
