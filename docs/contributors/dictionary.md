# Updating the Curated Dictionary

The curated dictionary is the English dictionary Harper uses as reference internally when analyzing or modifying English text.
It is common, especially with technical language, to come across words that are not in this dictionary.
[CONTRIBUTING](../../.github/CONTRIBUTING.md) describes how to propose a change.

There are two files you need to worry about.
[`harper-core/dictionary.dict`](../../harper-core/dictionary.dict) and [`harper-core/annotations.json`](../../harper-core/annotations.json).
The first is a list of words, tagged with modifiers defined in the second.

For example, all words, such as "move", tagged with `L`, will be expanded to two dictionary entries, "move" and "movement".
In `annotations.json`, this expansion rule looks like this:

```js title=annotations.json
{
	"L": {
		// A description of the rule.
		"#": "'-ment' suffix",
        // Denotes that the area of interest is at the _end_ of the base word.
		"kind": "suffix",
        // Declare that it is OK to use the result of the expansion with other expansions.
		"cross_product": true,
        // The actual replacement rules that result in an expansion.
		"replacements": [
			{
                // If present, remove this text from the area of interest before expansion.
				"remove": "",
				"add": "ment",
                // A simplified regex-like pattern that describes what the area of interest must look like in order for this particular replacement to be applied.
				"condition": "."
			}
		],
        // The metadata that should be applied to the expanded word.
		"target": [],
        // The metadata that should be applied to the base word.
		"base_metadata": {}
	}
}
```

Those familiar with `hunspell` might notice some similarities with their dictionary format.
The main differences are the [metadata fields](../../harper-core/src/dict_word_metadata.rs).

There is a separate section, `properties` that is specifically for special rules that add only metadata to the words they're applied to.

## Adding Nouns

You don't need to know any of the nitty-gritty details to add nouns to the dictionary.
Use the tool we have in the repo:

```bash
just addnoun <YOUR NOUN HERE>
```

[Set Up Your Environment](./environment.md) describes `just`.
