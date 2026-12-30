// SPDX-License-Identifier: GPL-3.0-only

//! Reuse the numeric registry, ownership markers and deletion fence inside each profile.
//! The inner lease owns only engine storage. Host services always use the outer profile.
use super::{Paths, ProfileId, ProfileInfo, ProfileLease, ProfileRegistry, ProfileState, invalid};
use crate::{appearance::AccentColor, context::ContainerId};
use std::io;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct ContainerInfo {
    pub id: ContainerId,
    pub name: String,
    pub color: AccentColor,
    pub icon: Option<String>,
}

impl ContainerInfo {
    fn read(record: ProfileInfo) -> io::Result<Self> {
        let color = record
            .color
            .ok_or_else(|| invalid("missing container colour"))?;
        let color = AccentColor::from_config_key(&color)
            .ok_or_else(|| invalid("invalid container colour"))?;
        Ok(Self {
            id: ContainerId::from_raw(record.id.raw())
                .ok_or_else(|| invalid("invalid container"))?,
            name: record.name,
            icon: record.icon,
            color,
        })
    }
}

fn named(id: ContainerId) -> io::Result<ProfileId> {
    ProfileId::from_raw(id.raw())
        .filter(|id| *id != ProfileId::DEFAULT)
        .ok_or_else(|| invalid("a named container is required"))
}

impl ProfileLease {
    fn container_registry(&self) -> io::Result<ProfileRegistry> {
        super::create_private_directory(&self.native_base)?;
        ProfileRegistry::open_in(Paths::for_profile_root(&self.native_base), "containers")
    }

    pub fn container(&self) -> Option<&ContainerInfo> {
        self.container.as_ref().map(|(info, _)| info)
    }

    pub fn container_id(&self) -> ContainerId {
        self.container()
            .map_or(ContainerId::DEFAULT, |info| info.id)
    }

    fn container_records(&self) -> io::Result<Vec<ProfileInfo>> {
        if !self.native_base.join("containers").try_exists()? {
            return Ok(Vec::new());
        }
        let mut records = self.container_registry()?.list()?;
        records.retain(|record| {
            record.id != ProfileId::DEFAULT && record.state == ProfileState::Active
        });
        Ok(records)
    }

    pub fn containers(&self) -> io::Result<Vec<ContainerInfo>> {
        self.container_records()?
            .into_iter()
            .map(ContainerInfo::read)
            .collect()
    }

    pub fn create_container(&self, name: &str, color: &str) -> io::Result<ContainerId> {
        self.create_styled_container(name, color, None)
    }

    pub fn create_styled_container(
        &self,
        name: &str,
        color: &str,
        icon: Option<&str>,
    ) -> io::Result<ContainerId> {
        if AccentColor::from_config_key(color).is_none() {
            return Err(invalid("Choose a container colour."));
        }
        if super::valid_name(name).is_err() {
            return Err(invalid("Enter a container name of 1 to 64 characters."));
        }
        let registry = self.container_registry()?;
        let id = registry.create_record(name, Some(color), icon, true, None)?;
        ContainerId::from_raw(id.raw()).ok_or_else(|| invalid("invalid container"))
    }

    pub fn update_container(
        &self,
        id: ContainerId,
        name: &str,
        color: AccentColor,
        icon: Option<&str>,
    ) -> io::Result<()> {
        self.container_registry()?.update_record(
            named(id)?,
            Some(name),
            Some(color.config_key()),
            icon,
            true,
        )
    }

    /// A lease on each container, or why that one cannot be opened. Fails only when the containers
    /// cannot be listed.
    pub fn container_leases(&self) -> io::Result<Vec<io::Result<Self>>> {
        let open = |record: ProfileInfo| {
            let id = ContainerId::from_raw(record.id.raw())
                .ok_or_else(|| invalid("invalid container"))?;
            self.in_container(id)
        };
        Ok(self.container_records()?.into_iter().map(open).collect())
    }

    /// Both leases must outlive the last page, queued request and native session.
    pub fn in_container(&self, id: ContainerId) -> io::Result<Self> {
        let key = named(id)?;
        let mut outer = self.registry.acquire(self.id)?;
        let registry = outer.container_registry()?;
        let inner = registry.acquire(key)?;
        let info = ContainerInfo::read(registry.get(key)?)?;
        outer.container = Some((info, Box::new(inner)));
        Ok(outer)
    }

    pub fn delete_container(&self, id: ContainerId) -> io::Result<()> {
        self.container_registry()?.delete(named(id)?)
    }
}
