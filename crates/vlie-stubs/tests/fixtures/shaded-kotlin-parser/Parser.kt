// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Compiled with kotlinc Parser.kt -module-name shaded-kotlin-parser and then
// relocated from `orig/grammar/` to `shaded/internal/orig/grammar/` in the
// same way Shadow relocates Kotlin JARs (rewriting bytecode class names,
// descriptors, generic signatures, and class entries in `@Metadata.d2`,
// while leaving compound JVM method descriptors in `@Metadata.d2` unrelocated).
package orig.grammar

import java.io.InputStream
import java.nio.file.Path

public interface ParserListener
public open class ErrorListener
public class RuleContext
public class TokenStream

public class Parser<T : ParserListener>(
    file: InputStream,
    private val errorListener: ErrorListener = ErrorListener(),
    private val startRule: (TokenStream) -> RuleContext = { RuleContext() },
    private val listenerFactory: (TokenStream) -> T,
) {
    public constructor(
        file: Path,
        errorListener: ErrorListener,
        listenerFactory: (TokenStream) -> T,
    ) : this(
        file = InputStream.nullInputStream(),
        errorListener = errorListener,
        listenerFactory = listenerFactory,
    )

    public constructor(
        file: String,
        errorListener: ErrorListener,
        listenerFactory: (TokenStream) -> T,
    ) : this(
        file = InputStream.nullInputStream(),
        errorListener = errorListener,
        listenerFactory = listenerFactory,
    )

    public fun listener(): T = listenerFactory(TokenStream())

    public companion object {
        public fun readOnlyInputStream(file: Path): InputStream = InputStream.nullInputStream()
    }
}
