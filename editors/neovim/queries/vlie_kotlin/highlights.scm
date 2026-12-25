;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0

; Highlights for the tree-sitter-kotlin grammar pinned in lua/vlie/pins.lua.
; Later patterns win.

(simple_identifier) @variable

[
  "abstract" "actual" "annotation" "as" "as?" "break" "break@" "by" "catch"
  "class" "companion" "const" "constructor" "continue" "continue@"
  "crossinline" "data" "delegate" "do" "dynamic" "else" "enum" "expect"
  "external" "field" "file" "final" "finally" "for" "fun" "get" "if" "import"
  "in" "infix" "init" "inline" "inner" "interface" "internal" "is" "lateinit"
  "noinline" "object" "open" "operator" "out" "override" "package" "param"
  "private" "property" "protected" "public" "receiver" "reified" "return"
  "return@" "sealed" "set" "setparam" "suspend" "tailrec" "throw" "try"
  "typealias" "val" "value" "var" "vararg" "when" "where" "while"
] @keyword

(function_declaration (simple_identifier) @function)
(call_expression (simple_identifier) @function.call)
(call_expression
  (navigation_expression (navigation_suffix (simple_identifier) @function.method.call)))
(parameter (simple_identifier) @variable.parameter)
(class_parameter (simple_identifier) @variable.member)
(enum_entry (simple_identifier) @constant)
(package_header (identifier) @module)

(type_identifier) @type

(annotation) @attribute
(label) @label

[(this_expression) (super_expression)] @variable.builtin
(boolean_literal) @boolean
(null_literal) @constant.builtin

[(integer_literal) (long_literal) (hex_literal) (bin_literal) (unsigned_literal)] @number
(real_literal) @number.float

(character_literal) @character
(string_literal) @string
(interpolated_identifier) @variable
[(line_comment) (multiline_comment) (shebang_line)] @comment

[
  "!" "!!" "!=" "!==" "%" "%=" "&" "&&" "*" "*=" "+" "++" "+=" "-" "--" "-="
  "->" ".." "..<" "/" "/=" "::" "<" "<=" "=" "==" "===" ">" ">=" "?:" "?."
  "||" ":"
] @operator

["(" ")" "[" "]" "{" "}"] @punctuation.bracket
["." "," ";"] @punctuation.delimiter
