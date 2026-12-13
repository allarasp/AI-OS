#!/usr/bin/env python3
"""Writes engine/data/practice/js.jsonl, the JavaScript practice tasks of
phase F (written for AI-OS). Each task: a prompt, test expressions that must
be true, a reference solution (checked by the engine test practice_tasks_are_sound
in Node). Edit here, run, then cargo test."""
import json
T = []
def t(id, prompt, tests, ref, held=False):
    T.append({"id": id, "split": "held" if held else "train", "prompt": prompt, "tests": tests, "ref": ref})

t("reverse_words", "Write a JavaScript function reverseWords(s) that returns the words of s in reverse order, separated by single spaces. Words are separated by one or more spaces; ignore leading and trailing spaces.",
  ['reverseWords("hello world") === "world hello"', 'reverseWords("  a  b   c ") === "c b a"', 'reverseWords("one") === "one"', 'reverseWords("   ") === ""'],
  'function reverseWords(s){return s.trim().split(/\\s+/).filter(Boolean).reverse().join(" ");}')
t("is_palindrome", "Write a JavaScript function isPalindrome(s) that returns true when s reads the same forwards and backwards, ignoring case and every character that is not a letter or a digit.",
  ['isPalindrome("A man, a plan, a canal: Panama") === true', 'isPalindrome("race a car") === false', 'isPalindrome("") === true', 'isPalindrome("No lemon, no melon") === true'],
  'function isPalindrome(s){const t=s.toLowerCase().replace(/[^a-z0-9]/g,"");return t===[...t].reverse().join("");}')
t("count_vowels", "Write a JavaScript function countVowels(s) that returns how many vowels (a, e, i, o, u, upper or lower case) s contains.",
  ['countVowels("Hello World") === 3', 'countVowels("xyz") === 0', 'countVowels("AEIOUaeiou") === 10'],
  'function countVowels(s){return (s.match(/[aeiou]/gi)||[]).length;}')
t("capitalize_words", "Write a JavaScript function capitalizeWords(s) that makes the first letter of every word upper case and the rest of the word lower case. Words are separated by single spaces.",
  ['capitalizeWords("hello wORLD") === "Hello World"', 'capitalizeWords("a") === "A"', 'capitalizeWords("") === ""'],
  'function capitalizeWords(s){return s.split(" ").map(w=>w?w[0].toUpperCase()+w.slice(1).toLowerCase():w).join(" ");}', held=True)
t("fizzbuzz", "Write a JavaScript function fizzBuzz(n) that returns an array of strings for the numbers 1 to n: \"Fizz\" for multiples of 3, \"Buzz\" for multiples of 5, \"FizzBuzz\" for multiples of both, otherwise the number as a string.",
  ['eq(fizzBuzz(5), ["1","2","Fizz","4","Buzz"])', 'fizzBuzz(15)[14] === "FizzBuzz"', 'eq(fizzBuzz(0), [])'],
  'function fizzBuzz(n){const r=[];for(let i=1;i<=n;i++)r.push(i%15===0?"FizzBuzz":i%3===0?"Fizz":i%5===0?"Buzz":String(i));return r;}')
t("sum_array", "Write a JavaScript function sum(arr) that returns the sum of the numbers in arr (0 for an empty array).",
  ['sum([1,2,3]) === 6', 'sum([]) === 0', 'sum([-5, 5, 10]) === 10'],
  'function sum(a){return a.reduce((x,y)=>x+y,0);}')
t("max_of", "Write a JavaScript function maxOf(arr) that returns the largest number in arr, or null when arr is empty. Do not use Math.max with spread (arrays may be very long).",
  ['maxOf([3, 9, 2]) === 9', 'maxOf([]) === null', 'maxOf([-3, -1, -7]) === -1', 'maxOf(Array.from({length: 200000}, (_, i) => i)) === 199999'],
  'function maxOf(a){if(!a.length)return null;let m=a[0];for(const x of a)if(x>m)m=x;return m;}')
t("unique", "Write a JavaScript function unique(arr) that returns a new array with the duplicates removed, keeping the first occurrence of each value in its original order.",
  ['eq(unique([1,2,1,3,2]), [1,2,3])', 'eq(unique([]), [])', 'eq(unique(["b","a","b"]), ["b","a"])'],
  'function unique(a){return [...new Set(a)];}')
t("chunk", "Write a JavaScript function chunk(arr, size) that splits arr into arrays of length size (the last one may be shorter).",
  ['eq(chunk([1,2,3,4,5], 2), [[1,2],[3,4],[5]])', 'eq(chunk([], 3), [])', 'eq(chunk([1,2,3], 3), [[1,2,3]])'],
  'function chunk(a,n){const r=[];for(let i=0;i<a.length;i+=n)r.push(a.slice(i,i+n));return r;}', held=True)
t("flatten", "Write a JavaScript function flatten(arr) that flattens nested arrays of any depth into one array.",
  ['eq(flatten([1,[2,[3,[4]]],5]), [1,2,3,4,5])', 'eq(flatten([]), [])', 'eq(flatten([[[]]]), [])'],
  'function flatten(a){return a.flat(Infinity);}')
t("count_by", "Write a JavaScript function countBy(arr) that returns an object mapping each distinct value of arr to how many times it occurs.",
  ['eq(countBy(["a","b","a"]), {a: 2, b: 1})', 'eq(countBy([]), {})', 'countBy([1,1,1])["1"] === 3'],
  'function countBy(a){const r={};for(const x of a)r[x]=(r[x]||0)+1;return r;}')
t("group_by_length", "Write a JavaScript function groupByLength(words) that returns an object whose keys are word lengths and whose values are arrays of the words with that length, in their original order.",
  ['eq(groupByLength(["a","bb","c","dd","eee"]), {1:["a","c"],2:["bb","dd"],3:["eee"]})', 'eq(groupByLength([]), {})'],
  'function groupByLength(w){const r={};for(const x of w)(r[x.length]=r[x.length]||[]).push(x);return r;}')
t("factorial", "Write a JavaScript function factorial(n) that returns n! for a whole number n >= 0 as a BigInt (factorial(0) is 1n).",
  ['factorial(0) === 1n', 'factorial(5) === 120n', 'factorial(25) === 15511210043330985984000000n'],
  'function factorial(n){let r=1n;for(let i=2n;i<=BigInt(n);i++)r*=i;return r;}', held=True)
t("fibonacci", "Write a JavaScript function fib(n) that returns the n-th Fibonacci number, with fib(0) = 0 and fib(1) = 1. It must be fast for n up to 70 (the result still fits exactly in a Number).",
  ['fib(0) === 0', 'fib(1) === 1', 'fib(10) === 55', 'fib(70) === 190392490709135'],
  'function fib(n){let a=0,b=1;for(let i=0;i<n;i++)[a,b]=[b,a+b];return a;}')
t("is_prime", "Write a JavaScript function isPrime(n) that returns true when the integer n is a prime number.",
  ['isPrime(2) === true', 'isPrime(1) === false', 'isPrime(0) === false', 'isPrime(97) === true', 'isPrime(91) === false', 'isPrime(-7) === false'],
  'function isPrime(n){if(n<2)return false;for(let i=2;i*i<=n;i++)if(n%i===0)return false;return true;}')
t("gcd", "Write a JavaScript function gcd(a, b) that returns the greatest common divisor of two non-negative integers (gcd(0, 0) is 0).",
  ['gcd(12, 18) === 6', 'gcd(7, 13) === 1', 'gcd(0, 5) === 5', 'gcd(0, 0) === 0'],
  'function gcd(a,b){while(b){[a,b]=[b,a%b];}return a;}')
t("primes_up_to", "Write a JavaScript function primesUpTo(n) that returns an array of all prime numbers less than or equal to n, in increasing order.",
  ['eq(primesUpTo(10), [2,3,5,7])', 'eq(primesUpTo(1), [])', 'primesUpTo(1000).length === 168'],
  'function primesUpTo(n){const s=new Array(n+1).fill(true),r=[];for(let i=2;i<=n;i++){if(s[i]){r.push(i);for(let j=i*i;j<=n;j+=i)s[j]=false;}}return r;}', held=True)
t("digit_sum", "Write a JavaScript function digitSum(n) that returns the sum of the decimal digits of the integer n (the sign is ignored).",
  ['digitSum(1234) === 10', 'digitSum(0) === 0', 'digitSum(-99) === 18'],
  'function digitSum(n){return String(Math.abs(n)).split("").reduce((s,d)=>s+Number(d),0);}')
t("round_to", "Write a JavaScript function roundTo(x, digits) that rounds the number x to the given number of decimal places, rounding halves away from zero, and returns a Number.",
  ['roundTo(1.005, 2) === 1.01', 'roundTo(2.5, 0) === 3', 'roundTo(-2.5, 0) === -3', 'roundTo(3.14159, 3) === 3.142'],
  'function roundTo(x,d){const s=Math.sign(x);return s*Number(Math.round(Number(Math.abs(x)+"e"+d))+"e-"+d);}')
t("to_roman", "Write a JavaScript function toRoman(n) that converts an integer from 1 to 3999 to a Roman numeral string.",
  ['toRoman(1) === "I"', 'toRoman(4) === "IV"', 'toRoman(1994) === "MCMXCIV"', 'toRoman(3999) === "MMMCMXCIX"'],
  'function toRoman(n){const v=[[1000,"M"],[900,"CM"],[500,"D"],[400,"CD"],[100,"C"],[90,"XC"],[50,"L"],[40,"XL"],[10,"X"],[9,"IX"],[5,"V"],[4,"IV"],[1,"I"]];let r="";for(const[k,s]of v)while(n>=k){r+=s;n-=k;}return r;}', held=True)
t("from_roman", "Write a JavaScript function fromRoman(s) that converts a valid Roman numeral string to its integer value.",
  ['fromRoman("III") === 3', 'fromRoman("IX") === 9', 'fromRoman("MCMXCIV") === 1994'],
  'function fromRoman(s){const v={I:1,V:5,X:10,L:50,C:100,D:500,M:1000};let r=0;for(let i=0;i<s.length;i++){const a=v[s[i]],b=v[s[i+1]]||0;r+=a<b?-a:a;}return r;}')
t("binary", "Write a JavaScript function toBinary(n) that returns the binary representation of a non-negative integer n as a string, without using toString(2).",
  ['toBinary(0) === "0"', 'toBinary(5) === "101"', 'toBinary(255) === "11111111"'],
  'function toBinary(n){if(n===0)return "0";let r="";while(n>0){r=(n%2)+r;n=Math.floor(n/2);}return r;}')
t("anagrams", "Write a JavaScript function areAnagrams(a, b) that returns true when the two strings contain the same letters in any order, ignoring case and spaces.",
  ['areAnagrams("Listen", "Silent") === true', 'areAnagrams("Dormitory", "dirty room") === true', 'areAnagrams("abc", "abd") === false', 'areAnagrams("aab", "abb") === false'],
  'function areAnagrams(a,b){const f=s=>s.toLowerCase().replace(/\\s/g,"").split("").sort().join("");return f(a)===f(b);}', held=True)
t("char_freq_top", "Write a JavaScript function mostFrequentChar(s) that returns the character that occurs most often in s; when several occur equally often, the one that appears first in s. Return null for an empty string.",
  ['mostFrequentChar("hello") === "l"', 'mostFrequentChar("abab") === "a"', 'mostFrequentChar("") === null', 'mostFrequentChar("bbaa") === "b"'],
  'function mostFrequentChar(s){if(!s)return null;const c={};let best=null;for(const ch of s)c[ch]=(c[ch]||0)+1;for(const ch of s)if(best===null||c[ch]>c[best])best=ch;return best;}')
t("compress", "Write a JavaScript function compress(s) that replaces runs of the same character by the character followed by the run length, e.g. \"aaabcc\" becomes \"a3b1c2\".",
  ['compress("aaabcc") === "a3b1c2"', 'compress("") === ""', 'compress("x") === "x1"'],
  'function compress(s){return s.replace(/(.)\\1*/g,m=>m[0]+m.length);}')
t("camel_to_snake", "Write a JavaScript function toSnakeCase(s) that converts a camelCase identifier to snake_case, e.g. \"userIdValue\" becomes \"user_id_value\".",
  ['toSnakeCase("userIdValue") === "user_id_value"', 'toSnakeCase("simple") === "simple"', 'toSnakeCase("aB") === "a_b"'],
  'function toSnakeCase(s){return s.replace(/[A-Z]/g,c=>"_"+c.toLowerCase());}')
t("snake_to_camel", "Write a JavaScript function toCamelCase(s) that converts a snake_case identifier to camelCase, e.g. \"user_id_value\" becomes \"userIdValue\".",
  ['toCamelCase("user_id_value") === "userIdValue"', 'toCamelCase("simple") === "simple"'],
  'function toCamelCase(s){return s.replace(/_([a-z])/g,(_,c)=>c.toUpperCase());}', held=True)
t("truncate", "Write a JavaScript function truncate(s, n) that returns s unchanged when it has at most n characters, otherwise its first n - 3 characters followed by \"...\" (so the result has exactly n characters).",
  ['truncate("hello", 10) === "hello"', 'truncate("hello world", 8) === "hello..."', 'truncate("abcdef", 6) === "abcdef"'],
  'function truncate(s,n){return s.length<=n?s:s.slice(0,n-3)+"...";}')
t("word_count", "Write a JavaScript function wordCount(s) that returns how many words s has. Words are separated by any whitespace; an empty or blank string has 0 words.",
  ['wordCount("one two  three") === 3', 'wordCount("") === 0', 'wordCount("  \\n ") === 0', 'wordCount("a\\tb\\nc") === 3'],
  'function wordCount(s){const t=s.trim();return t?t.split(/\\s+/).length:0;}')
t("pad_number", "Write a JavaScript function padNumber(n, width) that returns the non-negative integer n as a string with leading zeros up to width characters (longer numbers stay unchanged).",
  ['padNumber(7, 3) === "007"', 'padNumber(1234, 2) === "1234"', 'padNumber(0, 1) === "0"'],
  'function padNumber(n,w){return String(n).padStart(w,"0");}')
t("format_thousands", "Write a JavaScript function formatThousands(n) that writes the integer n with a space between each group of three digits, e.g. 1234567 becomes \"1 234 567\". Negative numbers keep their minus sign.",
  ['formatThousands(1234567) === "1 234 567"', 'formatThousands(999) === "999"', 'formatThousands(-1000) === "-1 000"', 'formatThousands(0) === "0"'],
  'function formatThousands(n){const s=String(Math.abs(n)).replace(/\\B(?=(\\d{3})+(?!\\d))/g," ");return (n<0?"-":"")+s;}', held=True)
t("parse_query", "Write a JavaScript function parseQuery(q) that parses a URL query string like \"a=1&b=hello%20world\" into an object of strings (decode percent-encoding; a key without = gets the value \"\"; a leading ? is ignored).",
  ['eq(parseQuery("a=1&b=hello%20world"), {a: "1", b: "hello world"})', 'eq(parseQuery("?x=&y"), {x: "", y: ""})', 'eq(parseQuery(""), {})'],
  'function parseQuery(q){const r={};q=q.replace(/^\\?/,"");if(!q)return r;for(const p of q.split("&")){const i=p.indexOf("=");const k=i<0?p:p.slice(0,i),v=i<0?"":p.slice(i+1);r[decodeURIComponent(k)]=decodeURIComponent(v);}return r;}')
t("build_query", "Write a JavaScript function buildQuery(obj) that turns an object into a URL query string like \"a=1&b=hello%20world\", keys in the object's order, with keys and values encoded by encodeURIComponent.",
  ['buildQuery({a: 1, b: "hello world"}) === "a=1&b=hello%20world"', 'buildQuery({}) === ""', 'buildQuery({"x y": "&"}) === "x%20y=%26"'],
  'function buildQuery(o){return Object.entries(o).map(([k,v])=>encodeURIComponent(k)+"="+encodeURIComponent(v)).join("&");}')
t("deep_clone", "Write a JavaScript function deepClone(x) that returns a deep copy of a value made of plain objects, arrays, strings, numbers, booleans and null.",
  ['(function(){ const a = {x: [1, {y: 2}]}; const b = deepClone(a); b.x[1].y = 3; return a.x[1].y === 2 && eq(deepClone(a), a); })()', 'deepClone(null) === null', 'deepClone(5) === 5'],
  'function deepClone(x){if(x===null||typeof x!=="object")return x;if(Array.isArray(x))return x.map(deepClone);const r={};for(const k in x)r[k]=deepClone(x[k]);return r;}')
t("deep_equal", "Write a JavaScript function deepEqual(a, b) that returns true when two values made of plain objects, arrays and primitives are structurally equal (same keys and equal values, key order does not matter).",
  ['deepEqual({a: 1, b: [1, 2]}, {b: [1, 2], a: 1}) === true', 'deepEqual([1, 2], [1, 2, 3]) === false', 'deepEqual({a: undefined}, {}) === false', 'deepEqual(null, {}) === false', 'deepEqual("x", "x") === true'],
  'function deepEqual(a,b){if(a===b)return true;if(a===null||b===null||typeof a!=="object"||typeof b!=="object")return false;if(Array.isArray(a)!==Array.isArray(b))return false;const ka=Object.keys(a),kb=Object.keys(b);if(ka.length!==kb.length)return false;return ka.every(k=>Object.prototype.hasOwnProperty.call(b,k)&&deepEqual(a[k],b[k]));}', held=True)
t("pick", "Write a JavaScript function pick(obj, keys) that returns a new object with only the given keys of obj (keys missing from obj are left out).",
  ['eq(pick({a: 1, b: 2, c: 3}, ["a", "c"]), {a: 1, c: 3})', 'eq(pick({a: 1}, ["z"]), {})'],
  'function pick(o,ks){const r={};for(const k of ks)if(k in o)r[k]=o[k];return r;}')
t("invert", "Write a JavaScript function invert(obj) that returns a new object whose keys are obj's values and whose values are obj's keys.",
  ['eq(invert({a: "x", b: "y"}), {x: "a", y: "b"})', 'eq(invert({}), {})'],
  'function invert(o){const r={};for(const[k,v]of Object.entries(o))r[v]=k;return r;}')
t("get_path", "Write a JavaScript function getPath(obj, path) that reads a nested value by a dotted path like \"a.b.0.c\" (numbers index arrays) and returns undefined when any step is missing.",
  ['getPath({a: {b: [{c: 5}]}}, "a.b.0.c") === 5', 'getPath({a: 1}, "a.b.c") === undefined', 'getPath({a: null}, "a.b") === undefined', 'getPath({x: 0}, "x") === 0'],
  'function getPath(o,p){for(const k of p.split(".")){if(o===null||o===undefined)return undefined;o=o[k];}return o;}', held=True)
t("sort_by_key", "Write a JavaScript function sortBy(arr, key) that returns a new array of the objects in arr sorted by the property key in ascending order; objects with equal keys keep their original order. The input array must not be changed.",
  ['eq(sortBy([{n: 3}, {n: 1}, {n: 2}], "n").map(o => o.n), [1, 2, 3])', '(function(){ const a = [{n: 2, i: 0}, {n: 1, i: 1}, {n: 2, i: 2}]; const s = sortBy(a, "n"); return eq(s.map(o => o.i), [1, 0, 2]) && a[0].i === 0; })()', 'eq(sortBy([{s: "b"}, {s: "a"}], "s").map(o => o.s), ["a", "b"])'],
  'function sortBy(a,k){return [...a].sort((x,y)=>x[k]<y[k]?-1:x[k]>y[k]?1:0);}')
t("median", "Write a JavaScript function median(arr) that returns the median of an array of numbers (the mean of the two middle values for an even length) without changing the array; null for an empty array.",
  ['median([3, 1, 2]) === 2', 'median([4, 1, 3, 2]) === 2.5', 'median([]) === null', '(function(){ const a = [3, 1, 2]; median(a); return eq(a, [3, 1, 2]); })()', 'median([10, 9, 1, 2, 100]) === 9'],
  'function median(a){if(!a.length)return null;const s=[...a].sort((x,y)=>x-y),m=s.length>>1;return s.length%2?s[m]:(s[m-1]+s[m])/2;}')
t("average", "Write a JavaScript function average(arr) that returns the arithmetic mean of the numbers in arr, or 0 for an empty array.",
  ['average([1, 2, 3, 4]) === 2.5', 'average([]) === 0', 'average([-1, 1]) === 0'],
  'function average(a){return a.length?a.reduce((x,y)=>x+y,0)/a.length:0;}', held=True)
t("range", "Write a JavaScript function range(start, end, step) that returns the numbers from start up to but not including end, in steps of step (default 1). A negative step counts down.",
  ['eq(range(0, 5), [0, 1, 2, 3, 4])', 'eq(range(1, 10, 3), [1, 4, 7])', 'eq(range(5, 0, -2), [5, 3, 1])', 'eq(range(3, 3), [])'],
  'function range(a,b,s=1){const r=[];if(s>0)for(let i=a;i<b;i+=s)r.push(i);else for(let i=a;i>b;i+=s)r.push(i);return r;}')
t("zip", "Write a JavaScript function zip(a, b) that pairs the elements of two arrays into an array of two-element arrays, stopping at the shorter one.",
  ['eq(zip([1, 2, 3], ["a", "b"]), [[1, "a"], [2, "b"]])', 'eq(zip([], [1]), [])'],
  'function zip(a,b){const n=Math.min(a.length,b.length),r=[];for(let i=0;i<n;i++)r.push([a[i],b[i]]);return r;}')
t("rotate", "Write a JavaScript function rotate(arr, k) that returns a new array rotated k places to the right (k may be larger than the length or negative for a left rotation).",
  ['eq(rotate([1, 2, 3, 4, 5], 2), [4, 5, 1, 2, 3])', 'eq(rotate([1, 2, 3], 4), [3, 1, 2])', 'eq(rotate([1, 2, 3], -1), [2, 3, 1])', 'eq(rotate([], 3), [])'],
  'function rotate(a,k){const n=a.length;if(!n)return [];k=((k%n)+n)%n;return a.slice(n-k).concat(a.slice(0,n-k));}', held=True)
t("intersection", "Write a JavaScript function intersection(a, b) that returns the values that occur in both arrays, without duplicates, in the order they first appear in a.",
  ['eq(intersection([1, 2, 2, 3], [2, 3, 4]), [2, 3])', 'eq(intersection([1], [2]), [])'],
  'function intersection(a,b){const s=new Set(b);return [...new Set(a)].filter(x=>s.has(x));}')
t("difference", "Write a JavaScript function difference(a, b) that returns the elements of a that are not in b, keeping their order and duplicates.",
  ['eq(difference([1, 2, 2, 3], [2]), [1, 3])', 'eq(difference([], [1]), [])', 'eq(difference([1, 1], []), [1, 1])'],
  'function difference(a,b){const s=new Set(b);return a.filter(x=>!s.has(x));}')
t("partition", "Write a JavaScript function partition(arr, pred) that returns two arrays: the elements for which pred returns true, and the others, both in the original order.",
  ['eq(partition([1, 2, 3, 4], x => x % 2 === 0), [[2, 4], [1, 3]])', 'eq(partition([], x => true), [[], []])'],
  'function partition(a,p){const y=[],n=[];for(const x of a)(p(x)?y:n).push(x);return [y,n];}', held=True)
t("binary_search", "Write a JavaScript function binarySearch(arr, x) that returns the index of x in the sorted array arr, or -1 when it is not there. It must use binary search.",
  ['binarySearch([1, 3, 5, 7, 9], 7) === 3', 'binarySearch([1, 3, 5], 4) === -1', 'binarySearch([], 1) === -1', 'binarySearch(Array.from({length: 100000}, (_, i) => 2 * i), 199998) === 99999'],
  'function binarySearch(a,x){let lo=0,hi=a.length-1;while(lo<=hi){const m=(lo+hi)>>1;if(a[m]===x)return m;if(a[m]<x)lo=m+1;else hi=m-1;}return -1;}')
t("merge_sorted", "Write a JavaScript function mergeSorted(a, b) that merges two sorted arrays of numbers into one sorted array.",
  ['eq(mergeSorted([1, 4, 6], [2, 3, 7]), [1, 2, 3, 4, 6, 7])', 'eq(mergeSorted([], [1]), [1])', 'eq(mergeSorted([1, 1], [1]), [1, 1, 1])'],
  'function mergeSorted(a,b){const r=[];let i=0,j=0;while(i<a.length&&j<b.length)r.push(a[i]<=b[j]?a[i++]:b[j++]);return r.concat(a.slice(i),b.slice(j));}')
t("sort_numbers", "Write a JavaScript function sortNumbers(arr) that returns a new array with the numbers of arr in ascending numeric order (note: the default sort compares strings).",
  ['eq(sortNumbers([10, 9, 1, 100]), [1, 9, 10, 100])', 'eq(sortNumbers([]), [])', '(function(){ const a = [2, 1]; sortNumbers(a); return a[0] === 2; })()'],
  'function sortNumbers(a){return [...a].sort((x,y)=>x-y);}', held=True)
t("balanced", "Write a JavaScript function isBalanced(s) that returns true when the brackets (), [] and {} in s are balanced and correctly nested. Other characters are ignored.",
  ['isBalanced("([]{})") === true', 'isBalanced("([)]") === false', 'isBalanced("((") === false', 'isBalanced("a(b)c") === true', 'isBalanced("") === true', 'isBalanced(")(") === false'],
  'function isBalanced(s){const st=[],p={")":"(","]":"[","}":"{"};for(const c of s){if("([{".includes(c))st.push(c);else if(c in p){if(st.pop()!==p[c])return false;}}return st.length===0;}')
t("eval_rpn", "Write a JavaScript function evalRPN(tokens) that evaluates an expression in reverse Polish notation given as an array of strings with the operators +, -, * and /. Division truncates toward zero.",
  ['evalRPN(["2", "1", "+", "3", "*"]) === 9', 'evalRPN(["4", "13", "5", "/", "+"]) === 6', 'evalRPN(["7", "-2", "/"]) === -3'],
  'function evalRPN(t){const s=[];for(const x of t){if("+-*/".includes(x)&&x.length===1){const b=s.pop(),a=s.pop();s.push(x==="+"?a+b:x==="-"?a-b:x==="*"?a*b:Math.trunc(a/b));}else s.push(Number(x));}return s[0];}')
t("matrix_transpose", "Write a JavaScript function transpose(m) that returns the transpose of a matrix given as an array of equally long rows.",
  ['eq(transpose([[1, 2, 3], [4, 5, 6]]), [[1, 4], [2, 5], [3, 6]])', 'eq(transpose([]), [])', 'eq(transpose([[1]]), [[1]])'],
  'function transpose(m){if(!m.length)return [];return m[0].map((_,j)=>m.map(r=>r[j]));}', held=True)
t("matrix_multiply", "Write a JavaScript function matMul(a, b) that multiplies two matrices (arrays of rows) and returns the product.",
  ['eq(matMul([[1, 2], [3, 4]], [[5, 6], [7, 8]]), [[19, 22], [43, 50]])', 'eq(matMul([[1, 2, 3]], [[1], [2], [3]]), [[14]])'],
  'function matMul(a,b){return a.map(r=>b[0].map((_,j)=>r.reduce((s,x,k)=>s+x*b[k][j],0)));}')
t("days_between", "Write a JavaScript function daysBetween(a, b) that returns the number of whole days from date a to date b, both given as \"YYYY-MM-DD\" strings (negative when b is earlier). Daylight saving time must not matter.",
  ['daysBetween("2024-01-01", "2024-03-01") === 60', 'daysBetween("2023-03-20", "2023-03-30") === 10', 'daysBetween("2024-01-10", "2024-01-01") === -9', 'daysBetween("2000-01-01", "2000-01-01") === 0'],
  'function daysBetween(a,b){const f=s=>{const[y,m,d]=s.split("-").map(Number);return Date.UTC(y,m-1,d);};return Math.round((f(b)-f(a))/86400000);}')
t("leap_year", "Write a JavaScript function isLeapYear(y) that returns true for leap years in the Gregorian calendar.",
  ['isLeapYear(2024) === true', 'isLeapYear(1900) === false', 'isLeapYear(2000) === true', 'isLeapYear(2023) === false'],
  'function isLeapYear(y){return (y%4===0&&y%100!==0)||y%400===0;}')
t("day_of_week", "Write a JavaScript function weekday(date) that returns the English name of the weekday (\"Monday\" ... \"Sunday\") for a date given as \"YYYY-MM-DD\", independent of the machine's time zone.",
  ['weekday("2024-01-01") === "Monday"', 'weekday("2000-02-29") === "Tuesday"', 'weekday("2026-12-24") === "Thursday"'],
  'function weekday(s){const[y,m,d]=s.split("-").map(Number);return ["Sunday","Monday","Tuesday","Wednesday","Thursday","Friday","Saturday"][new Date(Date.UTC(y,m-1,d)).getUTCDay()];}', held=True)
t("format_duration", "Write a JavaScript function formatDuration(seconds) that formats a whole number of seconds as \"H:MM:SS\" (hours not padded, minutes and seconds two digits).",
  ['formatDuration(0) === "0:00:00"', 'formatDuration(3661) === "1:01:01"', 'formatDuration(86399) === "23:59:59"', 'formatDuration(90000) === "25:00:00"'],
  'function formatDuration(s){const h=Math.floor(s/3600),m=Math.floor(s%3600/60),x=s%60;return h+":"+String(m).padStart(2,"0")+":"+String(x).padStart(2,"0");}')
t("parse_duration", "Write a JavaScript function parseDuration(s) that turns a string like \"1h 30m 15s\" (any of the parts may be missing, in that order) into a number of seconds.",
  ['parseDuration("1h 30m 15s") === 5415', 'parseDuration("45s") === 45', 'parseDuration("2h") === 7200', 'parseDuration("10m 5s") === 605'],
  'function parseDuration(s){let t=0;for(const[,n,u]of s.matchAll(/(\\d+)\\s*([hms])/g))t+=Number(n)*{h:3600,m:60,s:1}[u];return t;}')
t("celsius", "Write a JavaScript function toFahrenheit(c) that converts degrees Celsius to Fahrenheit, rounded to one decimal place (returns a Number).",
  ['toFahrenheit(0) === 32', 'toFahrenheit(100) === 212', 'toFahrenheit(-40) === -40', 'toFahrenheit(36.6) === 97.9'],
  'function toFahrenheit(c){return Math.round((c*9/5+32)*10)/10;}', held=True)
t("valid_email", "Write a JavaScript function isValidEmail(s) that returns true for strings of the form local@domain.tld: one @, a non-empty local part without spaces, and a domain with at least one dot whose parts are non-empty and contain no spaces.",
  ['isValidEmail("juku@aios.ee") === true', 'isValidEmail("a.b@c.d.ee") === true', 'isValidEmail("no-at.ee") === false', 'isValidEmail("a@b") === false', 'isValidEmail("a b@c.ee") === false', 'isValidEmail("a@@c.ee") === false', 'isValidEmail("a@c..ee") === false'],
  'function isValidEmail(s){return /^[^\\s@]+@[^\\s@.]+(\\.[^\\s@.]+)+$/.test(s);}')
t("extract_numbers", "Write a JavaScript function extractNumbers(s) that returns all numbers in the text as an array of Numbers, including negative numbers and decimals with a point, e.g. \"-3 apples and 2.5 kg\" gives [-3, 2.5].",
  ['eq(extractNumbers("-3 apples and 2.5 kg"), [-3, 2.5])', 'eq(extractNumbers("none"), [])', 'eq(extractNumbers("x10y20"), [10, 20])'],
  'function extractNumbers(s){return (s.match(/-?\\d+(\\.\\d+)?/g)||[]).map(Number);}')
t("isbn10", "Write a JavaScript function isbnCheck(s) that returns true when s is a valid ISBN-10: ten characters, the first nine digits, the last a digit or X (meaning 10), and the sum of each digit times its position (1 to 10) divisible by 11. Hyphens are ignored.",
  ['isbnCheck("0-306-40615-2") === true', 'isbnCheck("0306406153") === false', 'isbnCheck("080442957X") === true', 'isbnCheck("12345") === false'],
  'function isbnCheck(s){s=s.replace(/-/g,"");if(!/^\\d{9}[\\dX]$/.test(s))return false;let t=0;for(let i=0;i<10;i++)t+=(s[i]==="X"?10:Number(s[i]))*(i+1);return t%11===0;}', held=True)
t("luhn", "Write a JavaScript function luhn(s) that returns true when the digit string s passes the Luhn check (spaces are ignored).",
  ['luhn("4539 3195 0343 6467") === true', 'luhn("8273 1232 7352 0569") === false', 'luhn("0") === true'],
  'function luhn(s){s=s.replace(/ /g,"");let t=0;for(let i=0;i<s.length;i++){let d=Number(s[s.length-1-i]);if(i%2){d*=2;if(d>9)d-=9;}t+=d;}return t%10===0;}')
t("caesar", "Write a JavaScript function caesar(s, k) that shifts every English letter of s by k places in the alphabet (wrapping around, keeping case; k may be negative); other characters stay.",
  ['caesar("abc", 1) === "bcd"', 'caesar("XYZ", 3) === "ABC"', 'caesar("Hello, World!", 13) === "Uryyb, Jbeyq!"', 'caesar("a", -1) === "z"'],
  'function caesar(s,k){return s.replace(/[a-z]/gi,c=>{const b=c<="Z"?65:97;return String.fromCharCode(((c.charCodeAt(0)-b+k)%26+26)%26+b);});}')
t("counter", "Write a JavaScript function makeCounter() that returns an object with methods inc() (adds 1 and returns the new value), dec() (subtracts 1 and returns the new value) and value(). Each counter keeps its own count, starting at 0.",
  ['(function(){ const c = makeCounter(); c.inc(); c.inc(); c.dec(); return c.value() === 1; })()', '(function(){ const a = makeCounter(), b = makeCounter(); a.inc(); return b.value() === 0 && a.inc() === 2; })()'],
  'function makeCounter(){let n=0;return{inc:()=>++n,dec:()=>--n,value:()=>n};}')
t("memoize", "Write a JavaScript function memoize(f) that returns a function giving the same result as the one-argument function f but calling f only once for each distinct argument.",
  ['(function(){ let calls = 0; const g = memoize(x => { calls++; return x * 2; }); return g(2) === 4 && g(2) === 4 && g(3) === 6 && calls === 2; })()'],
  'function memoize(f){const m=new Map();return x=>{if(!m.has(x))m.set(x,f(x));return m.get(x);};}', held=True)
t("once", "Write a JavaScript function once(f) that returns a function that calls f only the first time it is called and returns that first result on every call.",
  ['(function(){ let n = 0; const g = once(() => ++n); return g() === 1 && g() === 1 && n === 1; })()'],
  'function once(f){let done=false,r;return(...a)=>{if(!done){done=true;r=f(...a);}return r;};}')
t("compose", "Write a JavaScript function compose(...fns) that returns a function applying the given functions from right to left, e.g. compose(f, g)(x) is f(g(x)). With no functions it returns the argument unchanged.",
  ['compose(x => x + 1, x => x * 2)(5) === 11', 'compose()(7) === 7'],
  'function compose(...f){return x=>f.reduceRight((v,g)=>g(v),x);}')
t("class_stack", "Write a JavaScript class Stack with methods push(x), pop() (returns undefined when empty), peek(), and a getter size.",
  ['(function(){ const s = new Stack(); s.push(1); s.push(2); return s.peek() === 2 && s.pop() === 2 && s.size === 1; })()', 'new Stack().pop() === undefined'],
  'class Stack{constructor(){this.a=[];}push(x){this.a.push(x);}pop(){return this.a.pop();}peek(){return this.a[this.a.length-1];}get size(){return this.a.length;}}', held=True)
t("class_queue", "Write a JavaScript class Queue with methods enqueue(x), dequeue() (the oldest element, or undefined when empty) and isEmpty().",
  ['(function(){ const q = new Queue(); q.enqueue("a"); q.enqueue("b"); return q.dequeue() === "a" && !q.isEmpty() && q.dequeue() === "b" && q.isEmpty(); })()', 'new Queue().dequeue() === undefined'],
  'class Queue{constructor(){this.a=[];this.h=0;}enqueue(x){this.a.push(x);}dequeue(){return this.h<this.a.length?this.a[this.h++]:undefined;}isEmpty(){return this.h>=this.a.length;}}')
t("lru_cache", "Write a JavaScript class LRUCache with a constructor taking the capacity, get(key) (the value or undefined; marks the key as recently used) and put(key, value) (when over capacity, removes the least recently used key).",
  ['(function(){ const c = new LRUCache(2); c.put("a", 1); c.put("b", 2); c.get("a"); c.put("c", 3); return c.get("b") === undefined && c.get("a") === 1 && c.get("c") === 3; })()', '(function(){ const c = new LRUCache(1); c.put("x", 1); c.put("x", 2); return c.get("x") === 2; })()'],
  'class LRUCache{constructor(n){this.n=n;this.m=new Map();}get(k){if(!this.m.has(k))return undefined;const v=this.m.get(k);this.m.delete(k);this.m.set(k,v);return v;}put(k,v){this.m.delete(k);this.m.set(k,v);if(this.m.size>this.n)this.m.delete(this.m.keys().next().value);}}')
t("event_emitter", "Write a JavaScript class Emitter with on(name, fn) (register a listener), off(name, fn) (remove it) and emit(name, ...args) (call every listener of that name with the arguments, in registration order; returns how many were called).",
  ['(function(){ const e = new Emitter(); let s = 0; const f = x => s += x; e.on("a", f); e.on("a", x => s += 10 * x); const n = e.emit("a", 2); e.off("a", f); e.emit("a", 1); return n === 2 && s === 32; })()', 'new Emitter().emit("none") === 0'],
  'class Emitter{constructor(){this.l={};}on(n,f){(this.l[n]=this.l[n]||[]).push(f);}off(n,f){this.l[n]=(this.l[n]||[]).filter(g=>g!==f);}emit(n,...a){const ls=(this.l[n]||[]).slice();for(const f of ls)f(...a);return ls.length;}}', held=True)
t("csv_parse", "Write a JavaScript function parseCSV(text) that parses simple CSV text (lines separated by \\n, fields by commas, no quoting) into an array of row arrays; an empty last line is ignored.",
  ['eq(parseCSV("a,b\\n1,2\\n"), [["a","b"],["1","2"]])', 'eq(parseCSV("x"), [["x"]])', 'eq(parseCSV("a,,c"), [["a","","c"]])'],
  'function parseCSV(t){return t.split("\\n").filter((l,i,a)=>!(i===a.length-1&&l==="")).map(l=>l.split(","));}')
t("csv_to_objects", "Write a JavaScript function csvToObjects(text) that parses CSV text whose first line has the column names (fields separated by commas, no quoting, lines by \\n) into an array of objects, one per data line; blank lines are ignored.",
  ['eq(csvToObjects("name,age\\nJuku,3\\nMari,5"), [{name: "Juku", age: "3"}, {name: "Mari", age: "5"}])', 'eq(csvToObjects("a,b\\n\\n1,2\\n"), [{a: "1", b: "2"}])', 'eq(csvToObjects("a"), [])'],
  'function csvToObjects(t){const l=t.split("\\n").filter(x=>x.trim()!=="");if(!l.length)return [];const h=l[0].split(",");return l.slice(1).map(r=>{const v=r.split(","),o={};h.forEach((k,i)=>o[k]=v[i]);return o;});}', held=True)
t("json_safe_parse", "Write a JavaScript function safeParse(text, fallback) that returns JSON.parse(text), or fallback when the text is not valid JSON.",
  ['eq(safeParse("{\\"a\\":1}", null), {a: 1})', 'safeParse("{bad", 7) === 7', 'safeParse("null", 1) === null'],
  'function safeParse(t,f){try{return JSON.parse(t);}catch(e){return f;}}')
t("template", "Write a JavaScript function fillTemplate(tpl, data) that replaces every {name} in tpl by data[name]; placeholders whose name is not in data stay as they are.",
  ['fillTemplate("Hi {name}, you are {age}", {name: "Juku", age: 3}) === "Hi Juku, you are 3"', 'fillTemplate("{x}{y}", {x: 1}) === "1{y}"', 'fillTemplate("none", {}) === "none"'],
  'function fillTemplate(t,d){return t.replace(/\\{(\\w+)\\}/g,(m,k)=>k in d?String(d[k]):m);}')
t("top_words", "Write a JavaScript function topWords(text, n) that returns the n most frequent words of text (lower-cased; words are runs of letters a-z), most frequent first, ties in alphabetical order.",
  ['eq(topWords("the cat and the hat and the bat", 2), ["the", "and"])', 'eq(topWords("b a c a b", 3), ["a", "b", "c"])', 'eq(topWords("", 3), [])'],
  'function topWords(t,n){const c={};for(const w of t.toLowerCase().match(/[a-z]+/g)||[])c[w]=(c[w]||0)+1;return Object.keys(c).sort((a,b)=>c[b]-c[a]||(a<b?-1:1)).slice(0,n);}', held=True)
t("longest_common_prefix", "Write a JavaScript function commonPrefix(words) that returns the longest prefix shared by all strings in the array (\"\" for an empty array).",
  ['commonPrefix(["flower", "flow", "flight"]) === "fl"', 'commonPrefix(["dog", "car"]) === ""', 'commonPrefix([]) === ""', 'commonPrefix(["same"]) === "same"'],
  'function commonPrefix(w){if(!w.length)return "";let p=w[0];for(const x of w)while(!x.startsWith(p))p=p.slice(0,-1);return p;}')
t("longest_word", "Write a JavaScript function longestWord(s) that returns the longest word in the sentence s (words are separated by spaces; the first one wins a tie; punctuation is part of the word).",
  ['longestWord("I like programming a lot") === "programming"', 'longestWord("ab cd") === "ab"', 'longestWord("") === ""'],
  'function longestWord(s){return s.split(" ").reduce((b,w)=>w.length>b.length?w:b,"");}')
t("power_set", "Write a JavaScript function subsets(arr) that returns all subsets of arr as arrays, each keeping the original element order; the order of the subsets does not matter.",
  ['subsets([1, 2, 3]).length === 8', 'subsets([]).length === 1 && subsets([])[0].length === 0', 'eq(subsets([1, 2]).map(s => s.join("")).sort(), ["", "1", "12", "2"])'],
  'function subsets(a){let r=[[]];for(const x of a)r=r.concat(r.map(s=>[...s,x]));return r;}', held=True)
t("permutations", "Write a JavaScript function permutations(s) that returns all distinct permutations of the string s, sorted alphabetically.",
  ['eq(permutations("abc"), ["abc", "acb", "bac", "bca", "cab", "cba"])', 'eq(permutations("aab"), ["aab", "aba", "baa"])', 'eq(permutations(""), [""])'],
  'function permutations(s){if(s.length<=1)return [s];const r=new Set();for(let i=0;i<s.length;i++)for(const p of permutations(s.slice(0,i)+s.slice(i+1)))r.add(s[i]+p);return [...r].sort();}')
t("count_change", "Write a JavaScript function countChange(amount, coins) that returns the number of different ways to make amount from unlimited coins of the given values (order does not matter).",
  ['countChange(4, [1, 2]) === 3', 'countChange(10, [5, 2, 3]) === 4', 'countChange(0, [1]) === 1', 'countChange(3, [2]) === 0'],
  'function countChange(n,c){const w=new Array(n+1).fill(0);w[0]=1;for(const x of c)for(let i=x;i<=n;i++)w[i]+=w[i-x];return w[n];}')
t("two_sum", "Write a JavaScript function twoSum(nums, target) that returns the indices [i, j] with i < j of the first pair (smallest j, then smallest i) whose values add up to target, or null.",
  ['eq(twoSum([2, 7, 11, 15], 9), [0, 1])', 'eq(twoSum([3, 2, 4], 6), [1, 2])', 'twoSum([1, 2], 7) === null'],
  'function twoSum(a,t){const m=new Map();for(let j=0;j<a.length;j++){if(m.has(t-a[j]))return [m.get(t-a[j]),j];if(!m.has(a[j]))m.set(a[j],j);}return null;}', held=True)
t("max_subarray", "Write a JavaScript function maxSubarray(nums) that returns the largest sum of a non-empty contiguous subarray.",
  ['maxSubarray([-2, 1, -3, 4, -1, 2, 1, -5, 4]) === 6', 'maxSubarray([-3, -1, -2]) === -1', 'maxSubarray([5]) === 5'],
  'function maxSubarray(a){let b=a[0],c=a[0];for(let i=1;i<a.length;i++){c=Math.max(a[i],c+a[i]);b=Math.max(b,c);}return b;}')
t("hex_color", "Write a JavaScript function hexToRgb(hex) that converts a colour like \"#ff8000\" or the short form \"#f80\" to an object {r, g, b} of numbers; it returns null for anything else.",
  ['eq(hexToRgb("#ff8000"), {r: 255, g: 128, b: 0})', 'eq(hexToRgb("#f80"), {r: 255, g: 136, b: 0})', 'hexToRgb("red") === null', 'hexToRgb("#12345") === null'],
  'function hexToRgb(h){let m=/^#([0-9a-f]{6}|[0-9a-f]{3})$/i.exec(h);if(!m)return null;let s=m[1];if(s.length===3)s=s.split("").map(c=>c+c).join("");return{r:parseInt(s.slice(0,2),16),g:parseInt(s.slice(2,4),16),b:parseInt(s.slice(4,6),16)};}')
t("rgb_to_hex", "Write a JavaScript function rgbToHex(r, g, b) that returns the colour as a lower-case \"#rrggbb\" string; values are clamped to 0..255 and rounded.",
  ['rgbToHex(255, 128, 0) === "#ff8000"', 'rgbToHex(0, 0, 0) === "#000000"', 'rgbToHex(300, -5, 15.4) === "#ff000f"'],
  'function rgbToHex(r,g,b){return "#"+[r,g,b].map(x=>Math.round(Math.min(255,Math.max(0,x))).toString(16).padStart(2,"0")).join("");}', held=True)
t("bmi", "Write a JavaScript function bmi(kg, cm) that returns the body mass index (weight in kg divided by the square of the height in metres) rounded to one decimal place, as a Number.",
  ['bmi(70, 175) === 22.9', 'bmi(90, 180) === 27.8', 'bmi(50, 160) === 19.5'],
  'function bmi(k,c){return Math.round(k/((c/100)**2)*10)/10;}')
t("loan_payment", "Write a JavaScript function monthlyPayment(principal, yearlyRatePercent, years) that returns the fixed monthly payment of an annuity loan, rounded to cents (a Number). With a 0% rate it is the principal divided by the number of months.",
  ['monthlyPayment(100000, 5, 30) === 536.82', 'monthlyPayment(12000, 0, 1) === 1000', 'monthlyPayment(10000, 3.6, 5) === 182.37'],
  'function monthlyPayment(p,r,y){const n=y*12,i=r/1200;const m=i===0?p/n:p*i/(1-Math.pow(1+i,-n));return Math.round(m*100)/100;}', held=True)
t("vat_net", "Write a JavaScript function netFromGross(gross, ratePercent) that returns the price without VAT for a price that includes VAT at the given rate, rounded to cents (a Number).",
  ['netFromGross(124, 24) === 100', 'netFromGross(10, 22) === 8.2', 'netFromGross(0, 24) === 0'],
  'function netFromGross(g,r){return Math.round(g/(1+r/100)*100)/100;}')
t("resistors", "Write a JavaScript function parallel(...ohms) that returns the total resistance of resistors in parallel, rounded to two decimal places (a Number).",
  ['parallel(100, 100) === 50', 'parallel(220, 330) === 132', 'parallel(1000, 2000, 3000) === 545.45', 'parallel(47) === 47'],
  'function parallel(...r){return Math.round(1/r.reduce((s,x)=>s+1/x,0)*100)/100;}')
t("ip_valid", "Write a JavaScript function isIPv4(s) that returns true when s is a dotted IPv4 address: four decimal numbers 0-255 separated by dots, without leading zeros (except 0 itself).",
  ['isIPv4("192.168.1.1") === true', 'isIPv4("255.255.255.255") === true', 'isIPv4("256.1.1.1") === false', 'isIPv4("1.2.3") === false', 'isIPv4("01.2.3.4") === false', 'isIPv4("1.2.3.4.5") === false', 'isIPv4("a.b.c.d") === false'],
  'function isIPv4(s){const p=s.split(".");return p.length===4&&p.every(x=>/^(0|[1-9]\\d{0,2})$/.test(x)&&Number(x)<=255);}', held=True)
t("subnet", "Write a JavaScript function inSubnet(ip, cidr) that returns true when the IPv4 address ip lies in the network cidr, written like \"192.168.1.0/24\".",
  ['inSubnet("192.168.1.42", "192.168.1.0/24") === true', 'inSubnet("192.168.2.1", "192.168.1.0/24") === false', 'inSubnet("10.1.2.3", "10.0.0.0/8") === true', 'inSubnet("1.2.3.4", "0.0.0.0/0") === true', 'inSubnet("192.168.1.5", "192.168.1.4/31") === true'],
  'function inSubnet(ip,c){const[n,b]=c.split("/");const f=s=>s.split(".").reduce((a,x)=>a*256+Number(x),0);const bits=Number(b);const m=bits===0?0:Math.pow(2,32)-Math.pow(2,32-bits);const and=(x)=>Number((BigInt(x)&BigInt(m)));return and(f(ip))===and(f(n));}')
t("bytes_human", "Write a JavaScript function humanBytes(n) that formats a byte count with binary units: below 1024 as \"N B\", otherwise in KiB, MiB, GiB or TiB with one decimal place, e.g. 1536 gives \"1.5 KiB\".",
  ['humanBytes(512) === "512 B"', 'humanBytes(1536) === "1.5 KiB"', 'humanBytes(1048576) === "1.0 MiB"', 'humanBytes(5 * 1024 ** 4) === "5.0 TiB"'],
  'function humanBytes(n){if(n<1024)return n+" B";const u=["KiB","MiB","GiB","TiB"];let i=-1;do{n/=1024;i++;}while(n>=1024&&i<u.length-1);return n.toFixed(1)+" "+u[i];}')
t("estonian_plural", "Write a JavaScript function itemsText(n) that returns an Estonian phrase for a number of files: \"1 fail\" for one, otherwise \"N faili\" (e.g. \"0 faili\", \"5 faili\").",
  ['itemsText(1) === "1 fail"', 'itemsText(0) === "0 faili"', 'itemsText(21) === "21 faili"'],
  'function itemsText(n){return n===1?"1 fail":n+" faili";}', held=True)
t("map_values", "Write a JavaScript function mapValues(obj, f) that returns a new object with the same keys whose values are f(value, key).",
  ['eq(mapValues({a: 1, b: 2}, x => x * 10), {a: 10, b: 20})', 'eq(mapValues({a: 1}, (v, k) => k + v), {a: "a1"})'],
  'function mapValues(o,f){const r={};for(const[k,v]of Object.entries(o))r[k]=f(v,k);return r;}')
t("sum_nested", "Write a JavaScript function sumNested(x) that returns the sum of all numbers found anywhere in a nested structure of arrays and plain objects (other values are ignored).",
  ['sumNested([1, {a: 2, b: [3, "4"]}, null]) === 6', 'sumNested({}) === 0', 'sumNested(5) === 5'],
  'function sumNested(x){if(typeof x==="number")return x;if(x&&typeof x==="object")return Object.values(x).reduce((s,v)=>s+sumNested(v),0);return 0;}')
t("tree_depth", "Write a JavaScript function depth(node) that returns the depth of a tree whose nodes look like {value, children: [...]} (a single node has depth 1; null has depth 0).",
  ['depth(null) === 0', 'depth({value: 1, children: []}) === 1', 'depth({value: 1, children: [{value: 2, children: [{value: 3, children: []}]}, {value: 4, children: []}]}) === 3'],
  'function depth(n){if(!n)return 0;return 1+Math.max(0,...n.children.map(depth));}', held=True)
t("bfs_shortest", "Write a JavaScript function shortestPath(graph, from, to) that returns the number of edges on the shortest path between two nodes of an unweighted graph given as an object of adjacency lists, or -1 when there is no path.",
  ['shortestPath({a: ["b"], b: ["c"], c: []}, "a", "c") === 2', 'shortestPath({a: ["b", "c"], b: ["d"], c: ["d"], d: []}, "a", "d") === 2', 'shortestPath({a: [], b: []}, "a", "b") === -1', 'shortestPath({a: []}, "a", "a") === 0'],
  'function shortestPath(g,f,t){const d={[f]:0},q=[f];while(q.length){const x=q.shift();if(x===t)return d[x];for(const y of g[x]||[])if(!(y in d)){d[y]=d[x]+1;q.push(y);}}return -1;}')
t("word_wrap", "Write a JavaScript function wrap(text, width) that breaks text into lines of at most width characters at spaces (a word longer than width gets a line of its own) and returns the lines joined with \\n. Words are separated by single spaces.",
  ['wrap("the quick brown fox", 10) === "the quick\\nbrown fox"', 'wrap("a b c", 1) === "a\\nb\\nc"', 'wrap("extraordinary words", 5) === "extraordinary\\nwords"', 'wrap("", 5) === ""'],
  'function wrap(t,w){const out=[];let line="";for(const x of t.split(" ").filter(Boolean)){if(!line)line=x;else if(line.length+1+x.length<=w)line+=" "+x;else{out.push(line);line=x;}}if(line)out.push(line);return out.join("\\n");}', held=True)
t("array_equal_sets", "Write a JavaScript function sameElements(a, b) that returns true when the two arrays contain the same values with the same counts, in any order.",
  ['sameElements([1, 2, 2], [2, 1, 2]) === true', 'sameElements([1, 2], [1, 2, 2]) === false', 'sameElements([], []) === true', 'sameElements([1, 1, 2], [1, 2, 2]) === false'],
  'function sameElements(a,b){if(a.length!==b.length)return false;const c=new Map();for(const x of a)c.set(x,(c.get(x)||0)+1);for(const x of b){if(!c.get(x))return false;c.set(x,c.get(x)-1);}return true;}')
held = sum(1 for x in T if x["split"] == "held")
ids = [x["id"] for x in T]
assert len(ids) == len(set(ids)), "duplicate ids"
with open(__import__("os").path.join(__import__("os").path.dirname(__import__("os").path.abspath(__file__)), "..", "engine", "data", "practice", "js.jsonl"), "w") as f:
    for x in T:
        f.write(json.dumps(x, ensure_ascii=False) + "\n")
print(len(T), "tasks,", held, "held out")
