; @author kongweiguang
; Highlight query for C++ (combining C and C++ rules from MIT-licensed tree-sitter-c/cpp queries).

(identifier) @variable

((identifier) @constant
 (#match? @constant "^[A-Z][A-Z\\d_]*$"))

; C and C++ keywords
[
  "break"
  "case"
  "catch"
  "class"
  "co_await"
  "co_return"
  "co_yield"
  "concept"
  "const"
  "consteval"
  "constexpr"
  "constinit"
  "continue"
  "default"
  "delete"
  "do"
  "else"
  "enum"
  "explicit"
  "extern"
  "final"
  "for"
  "friend"
  "if"
  "inline"
  "mutable"
  "namespace"
  "new"
  "noexcept"
  "override"
  "private"
  "protected"
  "public"
  "requires"
  "return"
  "sizeof"
  "static"
  "struct"
  "switch"
  "template"
  "throw"
  "try"
  "typedef"
  "typename"
  "union"
  "using"
  "virtual"
  "volatile"
  "while"
] @keyword

; Preprocessor
[
  "#define"
  "#elif"
  "#else"
  "#endif"
  "#if"
  "#ifdef"
  "#ifndef"
  "#include"
] @keyword
(preproc_directive) @keyword

; Operators
[
  "--"
  "-"
  "-="
  "->"
  "="
  "!="
  "*"
  "&"
  "&&"
  "+"
  "++"
  "+="
  "<"
  "=="
  ">"
  "||"
] @operator

[
  "."
  ";"
  "::"
  ","
] @punctuation.delimiter

; Literals
[
  (string_literal)
  (raw_string_literal)
  (system_lib_string)
] @string
(escape_sequence) @string.escape

(null) @constant.builtin
(null "nullptr" @constant.builtin)
(number_literal) @number
(char_literal) @number
(this) @variable.builtin

; Types
(field_identifier) @property
(statement_identifier) @label
(type_identifier) @type
(primitive_type) @type.builtin
(sized_type_specifier) @type.builtin
(auto) @type.builtin
((namespace_identifier) @type
 (#match? @type "^[A-Z]"))

; Functions and methods
(call_expression
  function: (identifier) @function)
(call_expression
  function: (qualified_identifier
    name: (identifier) @function))
(call_expression
  function: (field_expression
    field: (field_identifier) @function.method))
(template_function
  name: (identifier) @function)
(template_method
  name: (field_identifier) @function.method)
(function_declarator
  declarator: (identifier) @function)
(function_declarator
  declarator: (qualified_identifier
    name: (identifier) @function))
(function_declarator
  declarator: (field_identifier) @function.method)
(preproc_function_def
  name: (identifier) @function.builtin)

(comment) @comment
