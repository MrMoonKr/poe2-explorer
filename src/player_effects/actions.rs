//! A class's action files, read as the client reads them, and what one skill's action plays in each stance.
//!
//! A skill's `GrantedEffects.Animation` names an action of the player's action files by its key:
//! `Arc = Template::spell_projectile replace SKILL "arc";`. The files differ from the other object files
//! in ways the shared reader does not follow, so they are read here:
//!
//! * a statement ends at `;`, and its value may start on the next line and run over many;
//! * `stance Name "wild" { … }` blocks nest, and a stance has every action of the stances around it;
//! * a clip's `*` is the stance's wild card (the weapon it holds), the nearest one given, which a line may
//!   override with `wild_card_override "…"`;
//! * a value may be another action, as `@Idle` or `Melee::simple`, or a template, as
//!   `Template::t replace A "x"`, whose text has each word swapped; templates name templates;
//! * `then …;` adds a step to the action before it;
//! * `with_tag ClassSpecific replace "a" "b";` swaps text in the lines tagged `ClassSpecific`.

use crate::ui::animated_object_viewer::chain;
use crate::ui::links;
use crate::ui::object_viewer::Loader;

/// How deep actions and templates are followed for one action.
const MAX_DEPTH: usize = 12;

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
    Open,
    Close,
    End,
    Eq,
}

fn lex(text: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut s = String::new();
                for c in chars.by_ref() {
                    if c == '"' {
                        break;
                    }
                    s.push(c);
                }
                out.push(Tok::Str(s));
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            '{' => out.push(Tok::Open),
            '}' => out.push(Tok::Close),
            ';' => out.push(Tok::End),
            '=' => out.push(Tok::Eq),
            c if c.is_whitespace() => {}
            c => {
                let mut w = String::from(c);
                while let Some(&n) = chars.peek() {
                    if n.is_whitespace() || matches!(n, '"' | '{' | '}' | ';' | '=') {
                        break;
                    }
                    w.push(n);
                    chars.next();
                }
                out.push(Tok::Word(w));
            }
        }
    }
    out
}

/// One stance block, or the object's own: its wild card, its actions by key, each as its steps, and its stances.
#[derive(Debug, Clone, Default, PartialEq)]
struct Block {
    name: String,
    wild: Option<String>,
    lines: Vec<(String, Vec<Vec<Tok>>)>,
    stances: Vec<Block>,
}

impl Block {
    fn set(&mut self, key: String, steps: Vec<Vec<Tok>>) {
        match self.lines.iter_mut().find(|(k, _)| *k == key) {
            Some(line) => line.1 = steps,
            None => self.lines.push((key, steps)),
        }
    }

    /// Lays `other`, from a file that extends this one's, over this block.
    fn lay(&mut self, other: Block) {
        if other.wild.is_some() {
            self.wild = other.wild;
        }
        for (key, steps) in other.lines {
            self.set(key, steps);
        }
        for stance in other.stances {
            match self.stances.iter_mut().find(|s| s.name == stance.name) {
                Some(own) => own.lay(stance),
                None => self.stances.push(stance),
            }
        }
    }
}

/// Reads statements and stances up to the `}` that closes the block; `replaced` takes the class's swaps.
fn block(toks: &[Tok], at: &mut usize, out: &mut Block, replaced: &mut Vec<(String, String)>) {
    let mut last: Option<String> = None;
    while *at < toks.len() {
        if toks[*at] == Tok::Close {
            *at += 1;
            return;
        }
        if toks[*at] == Tok::Word("stance".into()) {
            if let Some(Tok::Word(name)) = toks.get(*at + 1) {
                let mut stance = Block { name: name.clone(), ..Block::default() };
                *at += 2;
                if let Some(Tok::Str(wild)) = toks.get(*at) {
                    stance.wild = Some(wild.clone());
                    *at += 1;
                }
                if toks.get(*at) == Some(&Tok::Open) {
                    *at += 1;
                    block(toks, at, &mut stance, replaced);
                }
                out.stances.push(stance);
                continue;
            }
        }
        let start = *at;
        while *at < toks.len() && !matches!(toks[*at], Tok::End | Tok::Close | Tok::Open) {
            *at += 1;
        }
        let statement = &toks[start..*at];
        match toks.get(*at) {
            Some(Tok::End) => *at += 1,
            // A block where a statement should be: read past it.
            Some(Tok::Open) => {
                *at += 1;
                block(toks, at, &mut Block::default(), &mut Vec::new());
            }
            _ => {}
        }
        match statement {
            [Tok::Word(key), Tok::Eq, value @ ..] => {
                out.set(key.clone(), vec![value.to_vec()]);
                last = Some(key.clone());
            }
            [Tok::Word(then), value @ ..] if then == "then" => {
                if let Some(line) = last.as_ref().and_then(|k| out.lines.iter_mut().find(|(key, _)| key == k)) {
                    line.1.push(value.to_vec());
                }
            }
            [Tok::Word(with), Tok::Word(tag), rest @ ..] if with == "with_tag" && tag == "ClassSpecific" => {
                for pair in rest.windows(3) {
                    if let [Tok::Word(r), Tok::Str(from), Tok::Str(to)] = pair {
                        if r == "replace" {
                            replaced.push((from.clone(), to.clone()));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// The object block of one action file: `animated_object "x.ao" "wild" { … }`.
fn object_block(text: &str, replaced: &mut Vec<(String, String)>) -> Option<Block> {
    let toks = lex(text);
    let start = toks.iter().position(|t| *t == Tok::Word("animated_object".into()))?;
    let mut at = start + 1;
    let mut root = Block::default();
    while let Some(Tok::Str(s)) = toks.get(at) {
        if at > start + 1 {
            root.wild = Some(s.clone());
        }
        at += 1;
    }
    if toks.get(at) != Some(&Tok::Open) {
        return None;
    }
    at += 1;
    block(&toks, &mut at, &mut root, replaced);
    Some(root)
}

/// One step of an action in one stance, with its words swapped and its wild card put in.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    /// The stances around the line, outermost first; empty for the object's own.
    pub stance: Vec<String>,
    /// What follows `::` in the key, as `alternating`, if anything.
    pub variant: Option<String>,
    /// Which step of the action, from 0.
    pub step: usize,
    pub clips: Vec<String>,
    /// `None` when the line names no timeline, so it plays no effects.
    pub timeline: Option<String>,
    pub problem: Option<String>,
}

impl Action {
    pub fn stance_label(&self) -> String {
        if self.stance.is_empty() { "(base)".to_string() } else { self.stance.join(" / ") }
    }
}

/// The class's actions: the object block of its action file with its parents' laid under it.
#[derive(Debug, Clone, Default)]
pub struct Actions {
    root: Block,
    class_swaps: Vec<(String, String)>,
}

/// What a step's tokens come to once actions and templates are followed: its tokens, and the swaps to make in them.
struct Literal {
    toks: Vec<Tok>,
    swaps: Vec<(String, String)>,
}

impl Actions {
    /// The actions `act` and the files it extends give.
    pub fn read(act: &str, loader: &mut Loader<'_>) -> Self {
        let mut out = Self::default();
        for (path, _) in chain(&links::normalize(act), loader) {
            let Some(text) = loader(&path).map(|b| crate::parsers::utils::decode_text_lossy(&b)) else { continue };
            if let Some(block) = object_block(&text, &mut out.class_swaps) {
                out.root.lay(block);
            }
        }
        out
    }

    fn parse(text: &str) -> Self {
        let mut out = Self::default();
        if let Some(block) = object_block(text, &mut out.class_swaps) {
            out.root = block;
        }
        out
    }

    /// Whether some stance gives an action named `name`, or a variant of it.
    pub fn has(&self, name: &str) -> bool {
        fn go(block: &Block, name: &str) -> bool {
            block.lines.iter().any(|(k, _)| key_names(k, name).is_some()) || block.stances.iter().any(|s| go(s, name))
        }
        go(&self.root, name)
    }

    /// The blocks from the root to each stance, depth first.
    fn paths(&self) -> Vec<Vec<&Block>> {
        fn go<'b>(block: &'b Block, path: &mut Vec<&'b Block>, out: &mut Vec<Vec<&'b Block>>) {
            path.push(block);
            out.push(path.clone());
            for s in &block.stances {
                go(s, path, out);
            }
            path.pop();
        }
        let mut out = Vec::new();
        go(&self.root, &mut Vec::new(), &mut out);
        out
    }

    /// Every step action `name` plays, in every stance that has it, with the stance's wild card put in; steps alike in clips and timeline are given once.
    pub fn resolve(&self, name: &str) -> Vec<Action> {
        let mut out: Vec<Action> = Vec::new();
        for path in self.paths() {
            let stance: Vec<String> = path.iter().skip(1).map(|b| b.name.clone()).collect();
            let wild = path.iter().rev().find_map(|b| b.wild.clone());
            // The nearest stance's line of each key, as the stance sees it.
            let mut keys: Vec<(&str, &Vec<Vec<Tok>>)> = Vec::new();
            for block in path.iter().rev() {
                for (key, steps) in &block.lines {
                    if key_names(key, name).is_some() && !keys.iter().any(|(k, _)| k == key) {
                        keys.push((key, steps));
                    }
                }
            }
            keys.reverse();
            for (key, steps) in keys {
                let variant = key_names(key, name).flatten();
                let mut step = 0;
                for toks in steps {
                    let literals = self.expand(&path, toks, Vec::new(), 0);
                    for literal in literals {
                        let action = match literal {
                            Err(problem) => Action { stance: stance.clone(), variant: variant.clone(), step, clips: Vec::new(), timeline: None, problem: Some(problem) },
                            Ok(literal) => self.action(&literal, &stance, variant.clone(), step, wild.as_deref()),
                        };
                        step += 1;
                        let same = |a: &Action| a.clips == action.clips && a.timeline == action.timeline && a.problem == action.problem && a.variant == action.variant;
                        if action.problem.is_some() || !out.iter().any(same) {
                            out.push(action);
                        }
                    }
                }
            }
        }
        out
    }

    /// The line `key` as stance `path` sees it: its own, else the nearest stance's around it.
    fn find<'b>(path: &[&'b Block], key: &str) -> Option<&'b Vec<Vec<Tok>>> {
        path.iter().rev().find_map(|b| b.lines.iter().find(|(k, _)| k == key).map(|(_, s)| s))
    }

    fn expand(&self, path: &[&Block], toks: &[Tok], swaps: Vec<(String, String)>, depth: usize) -> Vec<Result<Literal, String>> {
        if depth > MAX_DEPTH {
            return vec![Err("links too many actions deep".to_string())];
        }
        let (target, rest) = match toks.first() {
            Some(Tok::Str(_)) => return vec![Ok(Literal { toks: toks.to_vec(), swaps })],
            Some(Tok::Word(w)) => (w.trim_start_matches('@'), &toks[1..]),
            _ => return vec![Err("is empty".to_string())],
        };
        let Some(steps) = Self::find(path, target) else { return vec![Err(format!("names {} that is not there", target))] };
        // The words this line swaps go after those of the template it names, so the inner ones come first.
        let mut own = Vec::new();
        for pair in rest.windows(3) {
            if let [Tok::Word(r), Tok::Word(from), Tok::Str(to)] = pair {
                if r == "replace" {
                    own.push((from.clone(), to.clone()));
                }
            }
        }
        own.extend(swaps);
        steps.iter().flat_map(|step| self.expand(path, step, own.clone(), depth + 1)).collect()
    }

    fn action(&self, literal: &Literal, stance: &[String], variant: Option<String>, step: usize, wild: Option<&str>) -> Action {
        let class_specific = literal.toks.windows(2).any(|w| w == [Tok::Word("tag".into()), Tok::Word("ClassSpecific".into())]);
        let swap = |s: &str| {
            let mut s = s.to_string();
            for (from, to) in &literal.swaps {
                s = s.replace(from.as_str(), to);
            }
            if class_specific {
                for (from, to) in &self.class_swaps {
                    s = s.replace(from.as_str(), to);
                }
            }
            s
        };
        let after = |word: &str| literal.toks.windows(2).find_map(|w| match w {
            [Tok::Word(k), Tok::Str(v)] if k == word => Some(v.clone()),
            _ => None,
        });
        let wild = after("wild_card_override").or_else(|| wild.map(str::to_string));
        let clips_text = match literal.toks.first() {
            Some(Tok::Str(s)) => swap(s),
            _ => String::new(),
        };
        let clips: Vec<String> = clips_text
            .split(',')
            .filter_map(|c| c.split(|c: char| c.is_whitespace() || c == ':').find(|w| !w.is_empty()))
            .map(|c| match &wild {
                Some(w) => c.replace('*', w),
                None => c.to_string(),
            })
            .collect();
        let timeline = after("timeline").map(|t| links::normalize(&swap(&t)));
        let problem = clips.is_empty().then(|| "names no clip".to_string());
        Action { stance: stance.to_vec(), variant, step, clips, timeline, problem }
    }
}

/// Whether `key` is action `name` (`Some(None)`) or a variant of it (`Some(Some(variant))`).
fn key_names(key: &str, name: &str) -> Option<Option<String>> {
    let (base, variant) = match key.split_once("::") {
        Some((b, v)) => (b, Some(v.to_string())),
        None => (key, None),
    };
    (base.eq_ignore_ascii_case(name) && !base.eq_ignore_ascii_case("Template")).then_some(variant)
}

/// An action file that plays only `actions`, on `object`: the timelines are read, and the clips they name taken from their rigs, for these alone.
pub fn act_file(object: &str, actions: &[Action]) -> String {
    let mut text = format!("animated_object \"{}\"\n{{\n", object);
    for (i, action) in actions.iter().enumerate() {
        let Some(timeline) = &action.timeline else { continue };
        if action.clips.is_empty() {
            continue;
        }
        text.push_str(&format!("\tPlay{} = \"{}\" timeline \"{}\";\n", i, action.clips.join(", "), timeline));
    }
    text.push_str("}\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACT: &str = r#"animated_object "Metadata/Characters/Character.ao"
"unarmed"  // default wildcard
{
	Run =
	"
		walk_*_01
			: speed = 222
			: max_speed = 275,
		run_*_02
			: min_speed = 550.
	" timeline "Metadata/T/base.atl" tag Base;

	Idle = "idle_*_01" timeline "Metadata/T/base.atl";
	Taunt = @Idle;
	/* stance Claw "claw" { Idle = "x"; } */
	Template::spell_projectile_base =
	"
		SKILL_*_01SUFFIX_stationary
			: visual_variants = spell_projectile_*_01SUFFIX_moving
			: min_duration = 0.75,
		SKILL_*_02SUFFIX_stationary
	" timeline "Metadata/T/spell_projectile/SKILL.atl" tag HasAlternating;
	Template::spell_projectile = Template::spell_projectile_base replace SUFFIX "";
	Template::spell_projectile_alternating = Template::spell_projectile_base replace SUFFIX "a"; then Template::spell_projectile_base replace SUFFIX "b";
	Arc 		= Template::spell_projectile 		replace SKILL "arc";
	Arc::alternating 	= Template::spell_projectile_alternating 	replace SKILL "arc";
	Throne = "throne_idle_strdex_01" timeline "Metadata/T/i.atl" tag ClassSpecific;

	stance Unarmed
	{
		Melee = Melee::simple;
		Melee::simple = "attack_*_01" timeline "Metadata/T/m.atl";
		stance Shield "unarmed_shield"
		{
			Fulgurate =
			"
				galvanic_blades_*_01_stationary
					: min_duration = 0.615,
				galvanic_blades_*_02_stationary
			" timeline "Metadata/T/galvanic.atl" base_layer_override FixedRun FixedRunLayerBase wild_card_override "sword_shield";
			stance ShieldTown { }
		}
	}
}
"#;

    #[test]
    fn a_value_may_start_on_the_next_line_and_take_options() {
        let actions = Actions::parse(ACT);
        let run = actions.resolve("Run");
        assert_eq!(run[0].clips, vec!["walk_unarmed_01".to_string(), "run_unarmed_02".to_string()]);
        assert_eq!(run[0].timeline.as_deref(), Some("Metadata/T/base.atl"));
    }

    #[test]
    fn templates_nest_and_swap_every_word_they_are_given() {
        let actions = Actions::parse(ACT);
        let arc = actions.resolve("arc");
        let base = arc.iter().find(|a| a.variant.is_none() && a.stance.is_empty()).unwrap();
        assert_eq!(base.clips, vec!["arc_unarmed_01_stationary".to_string(), "arc_unarmed_02_stationary".to_string()]);
        assert_eq!(base.timeline.as_deref(), Some("Metadata/T/spell_projectile/arc.atl"));
        let alternating: Vec<&Action> = arc.iter().filter(|a| a.variant.as_deref() == Some("alternating") && a.stance.is_empty()).collect();
        assert_eq!(alternating.len(), 2, "a then step is a second step");
        assert_eq!(alternating[1].clips[0], "arc_unarmed_01b_stationary");
    }

    #[test]
    fn a_stance_has_the_actions_around_it_with_its_own_wild_card() {
        let actions = Actions::parse(ACT);
        let arc = actions.resolve("Arc");
        assert!(arc.iter().any(|a| a.stance == ["Unarmed", "Shield"] && a.clips[0] == "arc_unarmed_shield_01_stationary"));
        let fulgurate = actions.resolve("Fulgurate");
        assert_eq!(fulgurate.len(), 1, "the town stance under it plays the same, so it is given once");
        assert_eq!(fulgurate[0].clips, vec!["galvanic_blades_sword_shield_01_stationary".to_string(), "galvanic_blades_sword_shield_02_stationary".to_string()]);
        assert_eq!(fulgurate[0].stance, vec!["Unarmed".to_string(), "Shield".to_string()]);
    }

    #[test]
    fn links_to_other_actions_are_followed() {
        let actions = Actions::parse(ACT);
        assert_eq!(actions.resolve("Taunt")[0].clips, vec!["idle_unarmed_01".to_string()]);
        let melee = actions.resolve("Melee");
        assert!(melee.iter().any(|a| a.variant.is_none() && a.clips == ["attack_unarmed_01"]));
        assert!(actions.has("melee") && actions.has("fulgurate") && !actions.has("spell_projectile_base"));
        let broken = Actions::parse("animated_object \"x.ao\"\n{\n\tBroken = @Nowhere;\n}\n").resolve("Broken");
        assert!(broken[0].problem.is_some());
    }

    #[test]
    fn a_class_swaps_the_text_of_its_class_specific_lines() {
        let mut actions = Actions::parse(ACT);
        let mut swaps = Vec::new();
        let class = object_block("parent \"Metadata/Characters/Character.act\"\nanimated_object \"Metadata/Characters/Character.ao\"\n{\n\twith_tag ClassSpecific replace \"_strdex_\" \"_int_\";\n}\n\nmovement_speed 333\n", &mut swaps).unwrap();
        actions.root.lay(class);
        actions.class_swaps = swaps;
        assert_eq!(actions.resolve("Throne")[0].clips, vec!["throne_idle_int_01".to_string()]);
        assert_eq!(actions.resolve("Idle")[0].clips, vec!["idle_unarmed_01".to_string()]);
    }

    #[test]
    fn the_act_file_plays_only_the_lines_with_a_timeline() {
        let actions = [
            Action { stance: vec![], variant: None, step: 0, clips: vec!["a_unarmed_01".into()], timeline: Some("M/a.atl".into()), problem: None },
            Action { stance: vec![], variant: None, step: 0, clips: vec!["b_01".into()], timeline: None, problem: None },
        ];
        let text = act_file("Metadata/Characters/Str/StrFour.ao", &actions);
        let doc = crate::parsers::object_dsl::parse(&text);
        assert_eq!(doc.components[0].args, vec!["Metadata/Characters/Str/StrFour.ao"]);
        assert_eq!(doc.components[0].props.len(), 1);
        assert_eq!(doc.components[0].props[0].value, "\"a_unarmed_01\" timeline \"M/a.atl\"");
    }
}
