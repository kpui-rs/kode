; Python highlight query captures
(comment) @comment
(string) @string
(integer) @number
(float) @number
(true) @keyword
(false) @keyword
(none) @keyword
(function_definition name: (identifier) @function)
(class_definition name: (identifier) @type)
["def" "class" "return" "if" "elif" "else" "for" "while" "import" "from" "as" "with" "try" "except" "finally" "async" "await" "pass" "yield"] @keyword
