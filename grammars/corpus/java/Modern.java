import java.util.HashMap;
import java.util.List;
import java.util.Map;

/// Modern exercises syntax finalized from Java 21 to Java 25: Markdown
/// documentation comments, record patterns, guarded `case` labels and unnamed
/// variables. Module imports are in ModuleImport.java and flexible
/// constructor bodies in FlexibleConstructor.java.
///
/// - [List] and `code` render as Markdown.
public class Modern {

    sealed interface Expr permits Num, Add, Neg {}

    record Num(int value) implements Expr {}

    record Add(Expr left, Expr right) implements Expr {}

    record Neg(Expr inner) implements Expr {}

    static int eval(Expr expr) {
        return switch (expr) {
            case Num(var value) -> value;
            case Add(Num(var a), Num(var b)) when a == 0 -> b;
            case Add(var left, var right) -> eval(left) + eval(right);
            case Neg(Num _) -> -1;
            case Neg(var inner) -> -eval(inner);
        };
    }

    static int count(List<String> words) {
        int total = 0;
        for (String _ : words) {
            total++;
        }
        try {
            Integer.parseInt(words.getFirst());
        } catch (NumberFormatException _) {
            total--;
        }
        Map<String, Integer> lengths = new HashMap<>();
        words.forEach(word -> lengths.merge(word, word.length(), (_, b) -> b));
        return total + lengths.size();
    }

    static String classify(Object o) {
        if (o instanceof Add(Num(int a), var _) && a > 0) {
            return "positive sum";
        }
        return switch (o) {
            case null -> "null";
            case String s when s.isBlank() -> "blank";
            case String s -> "string " + s.length();
            case Integer i when i > 10 -> {
                String label = "big";
                yield label;
            }
            default -> "other";
        };
    }
}
