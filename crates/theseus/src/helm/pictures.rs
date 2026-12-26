//! Messages with pictures, from the bridge (`spec/Pictures.tla`).

use theseus_crew::talk;
use theseus_lang::Phrase;
use theseus_tui::{Eyes, Reply, WithPictures};

use super::{Helm, text};
use crate::words::Wrong;

/// Most models offered in place of one that takes no pictures.
const OTHERS: usize = 3;

impl Helm {
    /// The model that would answer now, and those that could if it takes no pictures: first what
    /// Theseus would fall back on, then what the aliases name, then one of each connected provider
    /// that costs about the same. `None`: nothing can answer.
    pub(super) fn who_sees(&self) -> Option<Eyes> {
        let ctx = &self.ctx;
        let model = ctx.orders.model.as_deref();
        let chain = talk::eyes(&ctx.setup, &ctx.world, model).ok()?;
        let first = chain.first()?;
        let mut eyes = Eyes {
            model: first.name.clone(),
            sees: first.sees,
            others: Vec::new(),
        };
        if eyes.sees {
            return Some(eyes);
        }
        let connector = &self.connector;
        let Ok(catalog) = connector.catalog() else {
            return Some(eyes);
        };
        let provider = |id: &theseus_ai::ProviderId| {
            let mut all = catalog.providers();
            all.find(|p| p.id == *id).map(|p| p.name.clone())
        };
        let mut seen = Vec::new();
        let mut add = |spec: &str| {
            let label = match catalog.resolve(spec) {
                Ok(m) if m.accepts_images() && connector.trouble(spec).is_none() => {
                    let at = provider(&m.provider).unwrap_or_else(|| m.provider.to_string());
                    format!("{} ({at})", m.name)
                }
                _ if spec.starts_with("mock:") => match talk::eyes_of(&ctx.setup, spec) {
                    Ok(e) if e.sees => e.name,
                    _ => return,
                },
                _ => return,
            };
            if eyes.others.len() < OTHERS && !seen.contains(&label) {
                seen.push(label.clone());
                eyes.others.push((spec.to_owned(), label));
            }
        };
        chain.iter().for_each(|e| add(&e.spec));
        catalog.aliases().keys().for_each(|alias| add(alias));
        let price = |m: &theseus_ai::Model| m.pricing.input + m.pricing.output;
        let now = catalog.resolve(&first.spec);
        let now_costs = now.as_ref().map_or(0.0, |m| price(m));
        let mut providers: Vec<_> = catalog.providers().map(|p| &p.id).collect();
        providers.sort_by_key(|id| now.as_ref().map_or(true, |m| m.provider != **id));
        for id in providers {
            let far = |m: &theseus_ai::Model| (price(m) - now_costs).abs();
            let nearest = catalog
                .models()
                .filter(|m| m.provider == *id && m.accepts_images())
                .min_by(|a, b| far(a).total_cmp(&far(b)));
            if let Some(m) = nearest {
                add(&format!("{}/{}", m.provider, m.id));
            }
        }
        Some(eyes)
    }

    /// Records what the sovereign said and sees that it is answered. Nothing is recorded when no
    /// model could answer it, or the one that would get its pictures takes none.
    pub(super) fn say_with(&self, said: WithPictures) -> Reply {
        let (setup, world) = (&self.ctx.setup, &self.ctx.world);
        let model = self.ctx.orders.model.as_deref();
        let yet = |e| Wrong::from(e).with(|lang, why| lang.helm.cannot_answer_yet(&why));
        talk::ready(setup, world, said.model.as_deref().or(model)).map_err(yet)?;
        if !said.pictures.is_empty() {
            let eyes = match &said.model {
                Some(spec) => vec![talk::eyes_of(setup, spec).map_err(text)?],
                None => talk::eyes(setup, world, model).map_err(yet)?,
            };
            if let Some(blind) = eyes.first().filter(|e| !e.sees) {
                let name = &blind.name;
                return Err(Phrase::of(|l| l.helm.takes_no_pictures(&name)));
            }
        }
        self.moor()?;
        let conversation = talk::conversation(setup, world).map_err(text)?;
        self.ctx
            .ledger()?
            .say_with(
                conversation,
                &said.words,
                said.about,
                &said.pictures,
                said.model.as_deref(),
                &said.pasted,
            )
            .map_err(text)?;
        self.answer_waiting();
        Ok(Phrase::default())
    }
}
