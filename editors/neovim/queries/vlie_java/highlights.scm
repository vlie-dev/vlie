;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0

; Highlights for the tree-sitter-java-orchard grammar pinned in lua/vlie/pins.lua.
; Later patterns win.

(identifier) @variable

[
  "abstract" "assert" "break" "case" "catch" "class" "continue" "default" "do"
  "else" "enum" "exports" "extends" "final" "finally" "for" "if" "implements"
  "import" "instanceof" "interface" "module" "native" "new" "non-sealed" "open"
  "opens" "package" "permits" "private" "protected" "provides" "public"
  "record" "requires" "return" "sealed" "static" "strictfp" "switch"
  "synchronized" "throw" "throws" "to" "transient" "transitive" "try" "uses"
  "volatile" "when" "while" "with" "yield"
] @keyword

(method_declaration name: (identifier) @function.method)
(method_invocation name: (identifier) @function.method.call)
(constructor_declaration name: (identifier) @constructor)
(formal_parameter name: (identifier) @variable.parameter)
(field_access field: (identifier) @variable.member)
(field_declaration declarator: (variable_declarator name: (identifier) @variable.member))
(enum_constant name: (identifier) @constant)
(package_declaration (scoped_identifier) @module)

(type_identifier) @type
(class_declaration name: (identifier) @type)
(interface_declaration name: (identifier) @type)
(enum_declaration name: (identifier) @type)
(record_declaration name: (identifier) @type)

[(boolean_type) (integral_type) (floating_point_type) (void_type)] @type.builtin

(annotation name: (identifier) @attribute)
(marker_annotation name: (identifier) @attribute)
"@" @attribute

[(this) (super)] @variable.builtin
[(true) (false)] @boolean
(null_literal) @constant.builtin

[
  (binary_integer_literal) (decimal_integer_literal) (hex_integer_literal)
  (octal_integer_literal)
] @number
[(decimal_floating_point_literal) (hex_floating_point_literal)] @number.float

(character_literal) @character
(string_literal) @string
[(line_comment) (block_comment)] @comment

[
  "!" "!=" "%" "%=" "&" "&&" "&=" "*" "*=" "+" "++" "+=" "-" "--" "-=" "->"
  "/" "/=" "::" "<" "<<" "<<=" "<=" "=" "==" ">" ">=" ">>" ">>=" ">>>" ">>>="
  "?" "^" "^=" "|" "|=" "||" "~" ":"
] @operator

["(" ")" "[" "]" "{" "}"] @punctuation.bracket
["." "," ";" "..."] @punctuation.delimiter
