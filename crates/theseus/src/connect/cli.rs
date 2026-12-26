//! `theseus models`, `model`, `login` and `logout`: what `/models` does on the bridge, from the
//! command line. None of them needs a World or a ledger.

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;

use clap::{Args, Subcommand};
use serde_json::json;
use theseus_ai::{CancellationToken, Catalog, Provider, Question, Secret, SignInEvent};
use theseus_lang::Phrase;
use theseus_tui::Filter;
use tokio::sync::oneshot;

use super::{ALIASES, Connector, Lack, price, provider, takes_key};
use crate::words::Wrong;

type Result<T> = std::result::Result<T, Wrong>;

#[derive(Args)]
pub struct From {
    /// Model catalog TOML (default: ~/.config/theseus/models.toml).
    #[arg(long)]
    catalog: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum Command {
    /// List the models Theseus knows, and whether each can be called now.
    Models {
        /// Only those whose id or name holds every word of this.
        filter: Option<String>,
        /// Only this provider's.
        #[arg(long)]
        provider: Option<String>,
        /// Only those that can be called now.
        #[arg(long)]
        ready: bool,
        /// Print a JSON array instead.
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        from: From,
    },
    /// Show which models the aliases `deep` and `fast` are and how they stand, or set one.
    Model {
        #[arg(requires = "model")]
        alias: Option<String>,
        /// As `theseus models` lists it: provider/id.
        model: Option<String>,
        #[command(flatten)]
        from: From,
    },
    /// Connect a provider: by its sign-in where it has one, else by an API key, typed hidden or
    /// read from stdin. Without a provider, list them.
    Login {
        provider: Option<String>,
        /// Store an API key, though the provider has a sign-in.
        #[arg(long)]
        key: bool,
        #[command(flatten)]
        from: From,
    },
    /// Forget the credential stored for a provider.
    Logout {
        provider: String,
        #[command(flatten)]
        from: From,
    },
}

pub fn run(command: Command) -> Result<()> {
    match command {
        Command::Models {
            filter,
            provider,
            ready,
            json,
            from,
        } => {
            let connector = Connector::new(from.catalog.as_deref());
            let filter = filter.unwrap_or_default();
            models(&connector, &filter, provider.as_deref(), ready, json)
        }
        Command::Model { alias, model, from } => {
            let connector = Connector::new(from.catalog.as_deref());
            match (alias, model) {
                (Some(alias), Some(model)) => {
                    let set = connector
                        .set_alias(&alias, &model)
                        .map_err(|trouble| trouble.with_command())?;
                    say(&format!("{alias} is {model}\n"));
                    for other in &set[1..] {
                        say(&format!("{other} had none and is it too\n"));
                    }
                    Ok(())
                }
                _ => aliases(&connector),
            }
        }
        Command::Login {
            provider: id,
            key,
            from,
        } => {
            let connector = Connector::new(from.catalog.as_deref());
            let catalog = connector.catalog()?;
            let Some(id) = id else {
                return providers(&connector, &catalog);
            };
            let provider = provider(&catalog, &id)?;
            login(&connector, provider, key)?;
            say(&format!("{} is connected\n", provider.name));
            if connector.trouble(ALIASES[0]).is_some() {
                say(&format!(
                    "`theseus models --provider {id}` lists its models, `theseus model deep {id}/<model>` picks one\n"
                ));
            }
            Ok(())
        }
        Command::Logout { provider: id, from } => {
            let connector = Connector::new(from.catalog.as_deref());
            let catalog = connector.catalog()?;
            let provider = provider(&catalog, &id)?;
            let cancel = CancellationToken::new();
            let forgetting = connector.keyring.forget(&provider.id, &cancel);
            let name = &provider.name;
            say(&match block_on(forgetting)?.map_err(|e| e.to_string())? {
                true => format!("forgot what was stored for {name}\n"),
                false => format!("nothing was stored for {name}\n"),
            });
            if let Ok(source) = connector.standing(provider) {
                say(&format!("it can still be called: {}\n", source.en()));
            }
            Ok(())
        }
    }
}

/// Prints for people or pipes. A reader that went away (`| head`) wants no more.
fn say(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}

fn block_on<F: Future>(future: F) -> Result<F::Output> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    Ok(runtime.block_on(future))
}

fn models(
    connector: &Connector,
    filter: &str,
    only: Option<&str>,
    ready: bool,
    as_json: bool,
) -> Result<()> {
    let filter = Filter::new(filter);
    let catalog = connector.catalog()?;
    if let Some(id) = only {
        provider(&catalog, id)?;
    }
    let mut rows = Vec::new();
    for provider in catalog.providers() {
        if only.is_some_and(|id| id != provider.id.0) {
            continue;
        }
        let standing = connector.standing(provider);
        if ready && standing.is_err() {
            continue;
        }
        let of_provider = catalog.models().filter(|m| m.provider == provider.id);
        rows.extend(
            of_provider
                .filter(|m| filter.keeps(&super::desk::row(m).searched()))
                .map(|model| (model, standing.clone())),
        );
    }
    rows.sort_by_key(|(model, _)| !filter.exact(&super::desk::row(model).searched()));
    if as_json {
        let rows: Vec<_> = rows
            .iter()
            .map(|(model, standing)| {
                json!({
                    "model": format!("{}/{}", model.provider, model.id),
                    "provider": model.provider,
                    "id": model.id,
                    "name": model.name,
                    "context_window": model.context_window,
                    "max_output": model.max_output,
                    "price": price(model).map(|(input, output)| json!({"input": input, "output": output})),
                    "ready": standing.is_ok(),
                    "standing": standing.as_ref().map_or_else(Lack::words, Clone::clone).en(),
                })
            })
            .collect();
        say(&format!("{:#}\n", json!(rows)));
        return Ok(());
    }
    if rows.is_empty() {
        return Err("no model matches".into());
    }
    let names: Vec<String> = rows
        .iter()
        .map(|(model, _)| format!("{}/{}", model.provider, model.id))
        .collect();
    let width = names.iter().map(String::len).max().unwrap_or(0);
    let lines = rows.iter().zip(&names).map(|((model, standing), name)| {
        let price = price(model).map_or(String::new(), |(i, o)| format!("${i} / ${o}"));
        let standing = shown(standing);
        format!(
            "{name:<width$}  {:>5}k  {price:<16}  {standing}\n",
            model.context_window / 1000
        )
    });
    say(&lines.collect::<String>());
    Ok(())
}

fn shown(standing: &std::result::Result<Phrase, Lack>) -> String {
    match standing {
        Ok(source) => super::ready(source).en().to_owned(),
        Err(lack) => lack.words().en().to_owned(),
    }
}

fn aliases(connector: &Connector) -> Result<()> {
    let catalog = connector.catalog()?;
    let others = catalog.aliases().keys().map(String::as_str);
    let others = others.filter(|alias| !ALIASES.contains(alias));
    let mut troubles = Vec::new();
    for name in ALIASES.into_iter().chain(others) {
        let model = catalog.resolve(name).ok();
        let trouble = connector.trouble(name);
        let standing = match (&trouble, model) {
            (Some(trouble), _) => trouble.words().en().to_owned(),
            (None, Some(model)) => {
                shown(&connector.standing(provider(&catalog, &model.provider.0)?))
            }
            (None, None) => String::new(),
        };
        match catalog.aliases().get(name) {
            Some(model) => say(&format!("{name:<6} {model}  {standing}\n")),
            None => say(&format!("{name:<6} {standing}\n")),
        }
        troubles.extend(trouble.map(|trouble| trouble.with_command()));
    }
    for trouble in troubles {
        say(&format!("{trouble}\n"));
    }
    Ok(())
}

fn providers(connector: &Connector, catalog: &Catalog) -> Result<()> {
    let mut rows: Vec<_> = catalog
        .providers()
        .map(|provider| (provider, connector.standing(provider)))
        .collect();
    rows.sort_by_key(|(_, standing)| standing.is_err());
    for (provider, standing) in rows {
        say(&format!(
            "{:<30} {:<32} {}\n",
            provider.id.0,
            provider.name,
            shown(&standing)
        ));
    }
    say("`theseus login <provider>` connects one\n");
    Ok(())
}

fn login(connector: &Connector, provider: &Provider, key: bool) -> Result<()> {
    if provider.endpoint.login.is_some() && !key {
        return sign_in(connector, provider);
    }
    if !takes_key(provider) {
        let why = match provider.endpoint.login {
            Some(_) => format!("{} takes no key, only its sign-in", provider.name),
            None => format!("{} needs no key", provider.name),
        };
        return Err(why.into());
    }
    let mut settings = Vec::new();
    for name in connector.keyring.settings(provider) {
        let value = ask(&format!("{name}: "), false)?.unwrap_or_default();
        if value.is_empty() {
            return Err(format!("{} needs {name}", provider.name).into());
        }
        settings.push((name, value));
    }
    let key = ask(&format!("API key for {}: ", provider.name), true)?.unwrap_or_default();
    if key.is_empty() {
        return Err("no key was given".into());
    }
    let cancel = CancellationToken::new();
    let storing = connector.store_key(&provider.id, Secret::new(key), settings, &cancel);
    Ok(block_on(storing)??)
}

/// One line from the terminal, not echoed if it is `hidden`; or the next line of stdin where that
/// is no terminal. `None`: there is none.
fn ask(prompt: &str, hidden: bool) -> Result<Option<String>> {
    let terminal = std::io::stdin().is_terminal();
    if terminal {
        eprint!("{prompt}");
    }
    let line = if terminal && hidden {
        theseus_tui::read_hidden().map_err(|e| e.to_string())?
    } else {
        let mut line = String::new();
        let read = std::io::stdin()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        (read > 0).then_some(line)
    };
    Ok(line.map(|line| line.trim().to_owned()))
}

/// Signs in, asking on the terminal. Ctrl-C ends the process, and with it the sign-in.
fn sign_in(connector: &Connector, provider: &Provider) -> Result<()> {
    // Reading a line blocks a thread, and a sign-in may go on without the answer, so the reader
    // has a thread of its own that nobody waits for.
    let (questions, asked) = mpsc::channel::<(Question, oneshot::Sender<String>)>();
    thread::spawn(move || {
        for (question, answer) in asked {
            if let Some(text) = put(&question) {
                let _ = answer.send(text);
            }
        }
    });
    let cancel = CancellationToken::new();
    let signing_in = connector.sign_in(provider, &cancel, |event| match event {
        SignInEvent::Open { url } => {
            say(&format!(
                "Open this page in a browser and sign in there:\n{url}\n"
            ));
        }
        SignInEvent::Code { url, code, .. } => {
            say(&format!(
                "Open {url} on any device and enter the code {code}\n"
            ));
        }
        SignInEvent::Notice { message } => say(&format!("{}\n", message.en())),
        SignInEvent::Ask { question, answer } => {
            let _ = questions.send((question, answer));
        }
    });
    Ok(block_on(signing_in)??)
}

/// Puts a question to the user. `None`: there will be no answer.
fn put(question: &Question) -> Option<String> {
    crate::print::complain!("{}", question.message.en());
    for (n, (_, label)) in question.options.iter().enumerate() {
        crate::print::complain!("  {}  {}", n + 1, label.en());
    }
    let answer = ask("> ", question.secret).ok()??;
    let picked = answer
        .parse::<usize>()
        .ok()
        .and_then(|n| question.options.get(n.checked_sub(1)?));
    Some(picked.map_or(answer, |(id, _)| id.clone()))
}
