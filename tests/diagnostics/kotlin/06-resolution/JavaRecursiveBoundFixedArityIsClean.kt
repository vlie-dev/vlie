//! expect: none
//! verdict: kotlinc 2.4.20 accept h=5fa94018ff561c0a
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Choices.java =====
public class Choices {
    public interface Key<T> {}
    public static final class Token implements Key<Token> {}
    public static <T extends Key<T>> int choose(T first, T second) { return 1; }
    @SafeVarargs
    public static <U extends Key<U>> boolean choose(U first, U... rest) { return true; }
}
// ===== file: Use.kt =====
fun fixed(token: Choices.Token): Int = Choices.choose(token, token)
fun variable(token: Choices.Token): Boolean = Choices.choose(token, token, token)
