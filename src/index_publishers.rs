use std::fmt::Display;

use reqwest::header::USER_AGENT;
use serde::{Deserialize, Serialize};

use crate::{
	done, fail, fatal,
	index::{self, PublisherAction},
	info,
	server::ApiResponse,
	util::{
		NiceUnwrap,
		config::Config,
		logging::{ask_confirm, ask_value},
	},
};

#[derive(Deserialize)]
struct TrustedPublisher {
	id: i32,
	repository_name: String,
	workflow_path: String,
	provider: String,
	environment: Option<String>,
	allowed_events: Vec<String>,
	allowed_ref_patterns: Option<Vec<String>>,
	created_by_display_name: String,
	created_at: String,
	last_used_at: Option<String>,
}

#[derive(Deserialize)]
struct OidcProvider {
	id: String,
	name: String,
	workflow_dir: String,
	events: Vec<String>,
	supports_environments: bool,
}

#[derive(Serialize)]
struct CreatePublisherPayload<'a> {
	provider: &'a str,
	repository: &'a str,
	workflow_path: &'a str,
	#[serde(skip_serializing_if = "Option::is_none")]
	environment: Option<&'a str>,
	allowed_events: &'a [String],
	#[serde(skip_serializing_if = "Option::is_none")]
	allowed_ref_patterns: Option<&'a [String]>,
}

impl TrustedPublisher {
	fn short(&self) -> String {
		format!(
			"#{}  {}  {} - {}",
			self.id, self.provider, self.repository_name, self.workflow_path
		)
	}
}

impl Display for CreatePublisherPayload<'_> {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		writeln!(f, "{}  {}", self.provider, self.repository)?;
		writeln!(f, "- Workflow: {}", self.workflow_path)?;
		if let Some(env) = &self.environment {
			writeln!(f, "- Environment: {env}")?;
		}
		writeln!(f, "- Events: {}", self.allowed_events.join(", "))?;
		let refs = if let Some(refs) = &self.allowed_ref_patterns {
			refs.join(", ")
		} else {
			"any".to_owned()
		};
		writeln!(f, "- Refs: {refs}")?;

		Ok(())
	}
}

impl Display for TrustedPublisher {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		writeln!(
			f,
			"#{}  {}  {}",
			self.id, self.provider, self.repository_name
		)?;
		let tab = " ".repeat(format!("#{}", self.id).len() + 2);
		writeln!(f, "{tab}- Workflow: {}", self.workflow_path)?;
		if let Some(env) = &self.environment {
			writeln!(f, "{tab}- Environment: {env}")?;
		}
		writeln!(f, "{tab}- Events: {}", self.allowed_events.join(", "))?;
		let refs = if let Some(refs) = &self.allowed_ref_patterns {
			refs.join(", ")
		} else {
			"any".to_owned()
		};
		writeln!(f, "{tab}- Refs: {refs}")?;
		writeln!(
			f,
			"{tab}- Added by {} on {}",
			self.created_by_display_name, self.created_at
		)?;
		let last = if let Some(last) = &self.last_used_at {
			last
		} else {
			"never"
		};
		writeln!(f, "{tab}- Last used: {last}")?;

		Ok(())
	}
}

#[derive(Deserialize)]
struct ModJson {
	id: String,
}

fn resolve_mod_id(explicit: Option<String>) -> Result<String, String> {
	if let Some(explicit) = explicit {
		return Ok(explicit);
	}

	let current_dir = std::env::current_dir().or(Err("Unable to get current directory"))?;
	let data = std::fs::read_to_string(current_dir.join("mod.json"))
		.map_err(|e| format!("Unable to read mod.json: {e}"))?;

	let mod_json: ModJson =
		serde_json::from_str(&data).map_err(|e| format!("Could not parse mod.json: {e}"))?;

	info!("Using mod {}", mod_json.id);
	Ok(mod_json.id)
}

fn get_workflows(dir: String) -> Option<Vec<String>> {
	let current_dir = std::env::current_dir()
		.ok()
		.nice_unwrap("Unable to get current directory");

	let workflows_dir = current_dir.join(dir).join("workflows");

	if !workflows_dir.exists() {
		return None;
	}

	let workflows = workflows_dir
		.read_dir()
		.ok()
		.nice_unwrap("Unable to read the workflows directory")
		.filter_map(Result::ok)
		.filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
		.filter_map(|e| e.file_name().into_string().ok())
		.collect::<Vec<String>>();

	(!workflows.is_empty()).then_some(workflows)
}

pub fn print_publishers(mod_id: Option<String>, config: &mut Config) {
	if config.index_token.is_none() {
		fatal!("You are not logged in");
	}

	let mod_id = resolve_mod_id(mod_id)
		.unwrap_or_else(|e| {
			fatal!("{e}. Run this command inside of a mod directory or pass --mod <id>")
		});
	let payload = fetch_publishers(&mod_id, config);

	if payload.is_empty() {
		done!("No trusted publishers configured for {mod_id}");
		return;
	}

	info!("Publishers for {mod_id}:");

	for publisher in payload {
		print!("{publisher}");
	}
}

fn fetch_publishers(mod_id: &str, config: &mut Config) -> Vec<TrustedPublisher> {
	let client = reqwest::blocking::Client::new();

	let url = index::get_index_url(format!("/v1/mods/{mod_id}/publishers"), config);

	let response = client
		.get(url)
		.header(USER_AGENT, "GeodeCLI")
		.bearer_auth(config.index_token.clone().unwrap())
		.send()
		.nice_unwrap("Unable to connect to Geode Index");

	if response.status() == 401 {
		config.index_token = None;
		config.save();
		fatal!("Invalid token. Please login again.");
	}

	if response.status() == 403 {
		fatal!("You can't view trusted publishers of this mod.")
	}

	if !response.status().is_success() {
		let body: ApiResponse<String> = response
			.json()
			.nice_unwrap("Unable to parse response from Geode Index");
		fatal!("Unable to fetch publishers: {}", body.error);
	}

	let publishers: ApiResponse<Vec<TrustedPublisher>> = response
		.json()
		.nice_unwrap("Unable to parse response from Geode Index");

	publishers.payload
}

pub fn publisher_action(action: PublisherAction, config: &mut Config) {
	if config.index_token.is_none() {
		fatal!("You are not logged in!");
	}

	match action {
		PublisherAction::Add {
			mod_id,
			provider,
			repo,
			workflow,
			environment,
			events,
			refs,
			yes,
		} => {
			let mod_id = resolve_mod_id(mod_id)
				.unwrap_or_else(|e| {
					fatal!("{e}. Run this command inside of a mod directory or pass --mod <id>")
				});

			let providers = fetch_providers(config);
			let provider_id = provider.unwrap_or_else(|| {
				if yes {
					fatal!("No provider");
				} else {
					providers[dialoguer::Select::with_theme(
						&dialoguer::theme::ColorfulTheme::default(),
					)
					.items(providers.iter().map(|p| p.name.clone()))
					.default(0)
					.interact()
					.nice_unwrap("Unable to get provider")]
					.id
					.clone()
				}
			});

			let provider = providers
				.iter()
				.find(|p| p.id == provider_id)
				.nice_unwrap(format!(
					"Provider has to be one of the following: {}",
					providers
						.iter()
						.map(|p| p.id.clone())
						.collect::<Vec<String>>()
						.join(", ")
				));

			let repo = if let Some(repo) = repo {
				repo
			} else {
				if yes {
					fatal!("No repository");
				}
				let git_repo = git2::Repository::discover(".").ok().and_then(|r| {
					r.find_remote("origin")
						.ok()
						.and_then(|remote| remote.url().and_then(parse_owner_repo))
				});
				ask_value("Repository (owner/name)", git_repo.as_deref(), true)
			};

			let workflow = if let Some(workflow) = workflow {
				workflow
			} else if yes {
				fatal!("No workflow file");
			} else if let Some(mut workflows) = get_workflows(provider.workflow_dir.clone()) {
				let index =
					dialoguer::Select::with_theme(&dialoguer::theme::ColorfulTheme::default())
						.items(workflows.iter())
						.default(0)
						.interact()
						.nice_unwrap("Unable to get workflow");
				workflows.swap_remove(index)
			} else {
				ask_value("Workflow file", Some("publish.yml"), true)
			};

			if !provider.supports_environments && environment.is_some() {
				fatal!("This provider does not support environments");
			}

			let environment = environment.or_else(|| {
				if !provider.supports_environments {
					return None;
				}
				if yes {
					return None;
				}
				let value = ask_value("Required environment", None, false);
				(!value.is_empty()).then_some(value)
			});

			let events = if events.is_empty() && yes {
				vec![
					"push".to_owned(),
					"release".to_owned(),
					"workflow_dispatch".to_owned(),
				]
			} else if events.is_empty() {
				dialoguer::MultiSelect::with_theme(&dialoguer::theme::ColorfulTheme::default())
					.items_checked(provider.events.iter().map(|e| {
						(
							e,
							["push", "release", "workflow_dispatch"].contains(&e.as_str()),
						)
					}))
					.interact()
					.nice_unwrap("Unable to get events")
					.into_iter()
					.map(|i| provider.events[i].clone())
					.collect()
			} else {
				events
			};
			if events.is_empty() {
				fatal!("Select at least one event");
			}
			if events.iter().any(|e| !provider.events.contains(e)) {
				fatal!(
					"Unsupported events. Use one or more of the following: {}",
					provider.events.join(", ")
				);
			}

			let refs = if refs.is_empty() && yes {
				vec![]
			} else if refs.is_empty() {
				ask_value("Refs (comma-separated)", None, false)
					.split(",")
					.map(str::trim)
					.filter(|s| !s.is_empty())
					.map(str::to_owned)
					.collect()
			} else {
				refs
			};

			let payload = &CreatePublisherPayload {
				provider: &provider_id,
				repository: &repo,
				workflow_path: &workflow,
				environment: environment.as_deref(),
				allowed_events: &events,
				allowed_ref_patterns: (!refs.is_empty()).then_some(refs.as_slice()),
			};

			if !yes {
				print!("{}", payload);

				if !ask_confirm("Add this trusted publisher?", true) {
					fail!("Aborting");
					return;
				}
			}

			let publisher = create_publisher(&mod_id, payload, config);

			done!(
				"Publisher #{} successfully created\n{}",
				publisher.id,
				publisher
			);
		}
		PublisherAction::Remove { mod_id, id, yes } => {
			let mod_id = resolve_mod_id(mod_id)
				.unwrap_or_else(|e| {
					fatal!("{e}. Run this command inside of a mod directory or pass --mod <id>")
				});

			let publishers = fetch_publishers(&mod_id, config);
			let id: i32 = if let Some(id) = id {
				id
			} else {
				if yes {
					fatal!("No publisher ID");
				}

				if publishers.is_empty() {
					done!("This mod has no publishers");
					return;
				}

				let index =
					dialoguer::Select::with_theme(&dialoguer::theme::ColorfulTheme::default())
						.items(publishers.iter().map(|p| p.short()))
						.interact()
						.nice_unwrap("Unable to get publisher ID");

				publishers[index].id
			};

			let publisher = publishers
				.iter()
				.find(|p| p.id == id)
				.nice_unwrap("Publisher not found");

			if !yes
				&& !ask_confirm(
					&format!(
						"Remove trusted publisher {} ({})? CI using it will no longer be able to publish.",
						id, publisher.repository_name
					),
					false,
				) {
				fail!("Aborting");
				return;
			}

			delete_publisher(&mod_id, id, config);

			done!("Publisher #{} successfully deleted", id);
		}
		PublisherAction::List { mod_id } => print_publishers(mod_id, config),
	}
}

fn fetch_providers(config: &mut Config) -> Vec<OidcProvider> {
	let client = reqwest::blocking::Client::new();

	let url = index::get_index_url("/v1/oidc/providers", config);

	let response = client
		.get(url)
		.header(USER_AGENT, "GeodeCLI")
		.send()
		.nice_unwrap("Unable to connect to Geode Index");

	let providers: ApiResponse<Vec<OidcProvider>> = response
		.json()
		.nice_unwrap("Unable to parse response from Geode Index");

	providers.payload
}

fn create_publisher(
	mod_id: &str,
	payload: &CreatePublisherPayload,
	config: &mut Config,
) -> TrustedPublisher {
	let client = reqwest::blocking::Client::new();

	let url = index::get_index_url(format!("/v1/mods/{mod_id}/publishers"), config);

	let response = client
		.post(url)
		.header(USER_AGENT, "GeodeCLI")
		.bearer_auth(config.index_token.clone().unwrap())
		.json(payload)
		.send()
		.nice_unwrap("Unable to connect to Geode Index");

	if response.status() == 401 {
		config.index_token = None;
		config.save();
		fatal!("Invalid token. Please login again.");
	}

	if response.status() == 403 {
		fatal!("You can't create trusted publishers for this mod.")
	}

	if !response.status().is_success() {
		let body: ApiResponse<String> = response
			.json()
			.nice_unwrap("Unable to parse response from Geode Index");
		fatal!("Unable to create a publisher: {}", body.error);
	}

	let publisher: ApiResponse<TrustedPublisher> = response
		.json()
		.nice_unwrap("Unable to parse response from Geode Index");

	publisher.payload
}

fn delete_publisher(mod_id: &str, pid: i32, config: &mut Config) {
	let client = reqwest::blocking::Client::new();

	let url = index::get_index_url(format!("/v1/mods/{mod_id}/publishers/{pid}"), config);

	let response = client
		.delete(url)
		.header(USER_AGENT, "GeodeCLI")
		.bearer_auth(config.index_token.clone().unwrap())
		.send()
		.nice_unwrap("Unable to connect to Geode Index");

	if response.status() == 401 {
		config.index_token = None;
		config.save();
		fatal!("Invalid token. Please login again.");
	}

	if response.status() == 403 {
		fatal!("You can't delete trusted publishers of this mod.")
	}

	if response.status() == 404 {
		fatal!("Publisher #{pid} not found on {mod_id}");
	}

	if !response.status().is_success() {
		let body: ApiResponse<String> = response
			.json()
			.nice_unwrap("Unable to parse response from Geode Index");
		fatal!("Unable to delete a publisher: {}", body.error);
	}
}

fn parse_owner_repo(url: &str) -> Option<String> {
	let url = url.trim_end_matches('/');
	let url = url.strip_suffix(".git").unwrap_or(url);
	let mut parts = url.rsplit(['/', ':']);
	let repo = parts.next().filter(|s| !s.is_empty())?;
	let owner = parts.next().filter(|s| !s.is_empty())?;
	Some(format!("{owner}/{repo}"))
}
