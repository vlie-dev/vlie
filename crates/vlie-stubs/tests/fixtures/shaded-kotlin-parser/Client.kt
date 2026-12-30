// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// Verdict: kotlinc 2.4.20 accept (compiled against shaded-kotlin-parser.jar)

package client

import shaded.internal.orig.grammar.ErrorListener
import shaded.internal.orig.grammar.Parser
import shaded.internal.orig.grammar.ParserListener
import shaded.internal.orig.grammar.RuleContext
import java.nio.file.Path

class MyListener : ParserListener

fun parseFull(file: Path): MyListener {
    val errorListener = ErrorListener()
    return Parser(
        file = Parser.readOnlyInputStream(file),
        errorListener = errorListener,
        startRule = { RuleContext() },
        listenerFactory = { _ -> MyListener() },
    ).listener()
}

fun parseDefaults(file: Path): MyListener {
    return Parser(
        file = Parser.readOnlyInputStream(file),
        listenerFactory = { _ -> MyListener() },
    ).listener()
}

fun parseOverloads(file: Path, text: String): Pair<MyListener, MyListener> {
    val errorListener = ErrorListener()
    val a = Parser(file = file, errorListener = errorListener, listenerFactory = { _ -> MyListener() }).listener()
    val b = Parser(file = text, errorListener = errorListener, listenerFactory = { _ -> MyListener() }).listener()
    return a to b
}
