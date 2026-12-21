#!/bin/bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

C=~/workspace/vlie/tests/.cache/check-corpus
B=~/workspace/vlie/target/release/vlie
run() {
  [ -f "$2" ] || { echo "MISSING $1"; return; }
  local l=$(wc -l < "$2" | tr -d ' ') d=$(mktemp -d)
  cp "$2" "$d/"
  echo "=== $1 | $l строк"
  /usr/bin/time -l "$B" check "$d" 2>&1 >/dev/null | egrep 'real|maximum resident'
  rm -rf "$d"
}
run "CTRL guava/LocalCache рукописный"  "$C/guava/guava/src/com/google/common/cache/LocalCache.java"
run "CTRL spring/SpelCompilation рукописный" "$C/spring-framework/spring-expression/src/test/java/org/springframework/expression/spel/SpelCompilationCoverageTests.java"
run "GEN TSqlLexer"      "$C/pmd/pmd-tsql/target/generated-sources/antlr4/net/sourceforge/pmd/lang/tsql/ast/TSqlLexer.java"
run "GEN JavaParserImpl" "$C/pmd/pmd-java/target/generated-sources/javacc/net/sourceforge/pmd/lang/java/ast/JavaParserImpl.java"
run "GEN KotlinParser"   "$C/pmd/pmd-kotlin/target/generated-sources/antlr4/net/sourceforge/pmd/lang/kotlin/ast/KotlinParser.java"
run "GEN SwiftParser"    "$C/pmd/pmd-swift/target/generated-sources/antlr4/net/sourceforge/pmd/lang/swift/ast/SwiftParser.java"
run "GEN PLSQLParserImpl" "$C/pmd/pmd-plsql/target/generated-sources/javacc/net/sourceforge/pmd/lang/plsql/ast/PLSQLParserImpl.java"
