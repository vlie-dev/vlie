// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import module java.base;
// <------ keyword.other.import.java
//     ^^^^^^ storage.modifier.java !storage.modifier.import.java
//            ^^^^ storage.modifier.import.java
import static java.util.Map.entry;
//     ^^^^^^ storage.modifier.java

/// A Markdown documentation comment (JEP 467, Java 23) is a comment.
// <--- comment.line.double-slash.java

final String greeting = "Hello";
// <----- storage.modifier.java
//                      ^^^^^^^ string.quoted.double.java

String greet(String name) {
// <------ storage.type.java
//     ^^^^^ meta.method.java entity.name.function.java
//                  ^^^^ variable.parameter.java
    return switch (name) {
        case String s when s.isBlank() -> "blank";
//      ^^^^ keyword.control.java
//                    ^^^^ keyword.control.java
//                                     ^^ storage.type.function.arrow.java
        default -> name;
    };
}

record Pair(Object left, Object right) {}

int depth(Object o) {
    if (o instanceof Pair(Pair(var a, _), var b) && a != b) {
//        ^^^^^^^^^^ keyword.operator.instanceof.java
//                   ^^^^ storage.type.java !entity.name.function.java
//                        ^^^^ storage.type.java !entity.name.function.java
//                             ^^^ storage.type.local.java
//                                    ^ variable.language.wildcard.java
        return 2;
    }
    return switch (o) {
        case Pair(Pair _, var right) when right == null -> 1;
//           ^^^^ storage.type.java !entity.name.function.java
//                ^^^^ storage.type.java
//                     ^ variable.language.wildcard.java
//                        ^^^ storage.type.local.java
//                                   ^^^^ keyword.control.java
        case Pair p -> 0;
//           ^^^^ storage.type.java
        default -> -1;
    };
}

class Positive {
    final int value;

    Positive(int value) {
        if (value <= 0) throw new IllegalArgumentException();
        super();
//      ^^^^^ variable.language.java
        this.value = value;
    }

    String text() {
        return """
            a "quoted" word \t
            """;
    }
//  ^ punctuation.section.method.end.bracket.curly.java
}

void main() {
// <---- storage.type.primitive.java
//   ^^^^ meta.method.java entity.name.function.java
    IO.println(greet("Vlie"));
}
