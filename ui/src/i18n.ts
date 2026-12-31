export const locales = ["en", "pt-BR"] as const;

export type Locale = (typeof locales)[number];

export type MessageKey =
  | "app.eyebrow"
  | "app.title"
  | "app.status"
  | "app.locale"
  | "app.english"
  | "app.portuguese"
  | "status.connecting"
  | "status.ready"
  | "status.offline"
  | "workspace.eyebrow"
  | "workspace.title"
  | "workspace.description"
  | "workspace.configured"
  | "workspace.printer"
  | "workspace.printers"
  | "workspace.core"
  | "workspace.coreValue"
  | "workspace.gui"
  | "workspace.guiValue"
  | "workspace.monitoring"
  | "profiles.label"
  | "profiles.select"
  | "profiles.remove"
  | "profiles.add"
  | "profiles.save"
  | "profiles.empty"
  | "profiles.loading"
  | "profiles.error"
  | "common.retry"
  | "common.refreshFailed"
  | "common.close"
  | "common.cancel"
  | "common.removing"
  | "common.adding"
  | "common.saving"
  | "common.loading"
  | "footer.starting"
  | "footer.private"
  | "drivers.title"
  | "drivers.description"
  | "drivers.empty"
  | "removal.title"
  | "removal.description"
  | "removal.confirm"
  | "removal.error"
  | "addition.title"
  | "addition.description"
  | "addition.name"
  | "addition.driver"
  | "addition.host"
| "addition.serial"
| "addition.model"
| "addition.modelPending"
| "addition.modelHint"
  | "addition.timeout"
  | "addition.timeoutHint"
  | "addition.timeoutInvalid"
  | "addition.accessCode"
  | "addition.accessCodeKeep"
  | "addition.insecure"
  | "addition.confirm"
  | "addition.error"
  | "addition.discover"
  | "addition.useDiscovery"
  | "addition.discardTitle"
  | "addition.discardDescription"
  | "addition.discardConfirm"
  | "tls.title"
  | "tls.description"
  | "tls.refresh"
  | "tls.confirmTitle"
  | "tls.confirmDescription"
  | "tls.confirm"
  | "dashboard.emptyTitle"
  | "dashboard.emptyDescription"
  | "dashboard.title"
  | "dashboard.refresh"
  | "dashboard.refreshing"
  | "dashboard.state"
  | "dashboard.job"
  | "dashboard.progress"
  | "dashboard.noJob"
  | "dashboard.temperature"
  | "dashboard.cameraUnavailable"
  | "dashboard.cameraPreview"
  | "dashboard.cameraStream"
  | "dashboard.cameraSnapshot"
  | "dashboard.files"
  | "dashboard.loadFiles"
  | "dashboard.noFiles"
  | "dashboard.fileCount"
  | "dashboard.moreFiles"
  | "dashboard.jobs"
  | "dashboard.print"
  | "dashboard.pause"
  | "dashboard.resume"
  | "dashboard.cancel"
  | "dashboard.emergency"
  | "dashboard.actionError"
  | "dashboard.monitoring"
  | "dashboard.monitoringError"
  | "dashboard.cliOnly"
  | "dashboard.nozzle"
  | "dashboard.bed"
  | "dashboard.decrease"
  | "dashboard.increase"
  | "dashboard.fan"
  | "dashboard.motion"
  | "dashboard.home"
  | "job.title"
  | "job.description"
  | "job.confirm"
  | "job.error"
  | "common.sending"
  | "diagnostics.title"
  | "diagnostics.description"
  | "diagnostics.redacted"
  | "diagnostics.noReport"
  | "diagnostics.open"
  | "nav.ariaLabel"
  | "nav.printers"
  | "nav.settings"
  | "nav.files"
  | "nav.cameras"
  | "camerasView.description"
  | "camerasView.add"
  | "camerasView.edit"
  | "camerasView.actions"
  | "camerasView.remove"
  | "camerasView.empty"
  | "camerasView.emptyHint"
  | "camerasView.formDescription"
  | "camerasView.username"
  | "camerasView.password"
  | "camerasView.passwordKeep"
  | "camerasView.rtspPort"
  | "camerasView.printers"
  | "camerasView.printersHint"
  | "camerasView.notLinked"
  | "camerasView.connectionHint"
  | "camerasView.saved"
  | "camerasView.removed"
  | "camerasView.passwordNotDeleted"
  | "camerasView.removeTitle"
  | "camerasView.removeDescription"
  | "camerasView.quality"
  | "camerasView.qualityHigh"
  | "camerasView.qualityLow"
  | "camerasView.feed"
  | "camerasView.builtInFeed"
  | "nav.plugs"
  | "plugsView.description"
  | "plugsView.add"
  | "plugsView.edit"
  | "plugsView.actions"
  | "plugsView.remove"
  | "plugsView.empty"
  | "plugsView.emptyHint"
  | "plugsView.formDescription"
  | "plugsView.username"
  | "plugsView.host"
  | "plugsView.nameHint"
  | "plugsView.password"
  | "plugsView.passwordKeep"
  | "plugsView.printers"
  | "plugsView.cameras"
  | "plugsView.attachmentsHint"
  | "plugsView.attachedNone"
  | "plugsView.connectionHint"
  | "plugsView.saved"
  | "plugsView.removed"
  | "plugsView.passwordNotDeleted"
  | "plugsView.attachmentsFailed"
  | "plugsView.removeTitle"
  | "plugsView.removeDescription"
  | "plugsView.relayOn"
  | "plugsView.relayOff"
  | "plugsView.relayUnknown"
  | "plugsView.lastKnown"
  | "plugsView.stale"
  | "plugsView.observed"
  | "plugsView.power"
  | "plugsView.noReading"
  | "plugsView.connection.unknown"
  | "plugsView.connection.online"
  | "plugsView.connection.unreachable"
  | "plugsView.connection.authFailed"
  | "plugControl.editCredentials"
  | "plugsView.connection.locked"
  | "plugsView.connection.unsupported"
  | "plugControl.on"
  | "plugControl.off"
  | "plugControl.turnOnLabel"
  | "plugControl.turnOffLabel"
  | "plugControl.offTitle"
  | "plugControl.offDescription"
  | "plugControl.none"
  | "plugControl.working"
  | "plugControl.checkStatus"
  | "plugControl.checkStatusLabel"
  | "plugControl.activity.printing"
  | "plugControl.activity.paused"
  | "plugControl.activity.heating"
  | "plugControl.activity.drying"
  | "errors.plugInvalidUsername"
  | "errors.plugInvalidPassword"
  | "errors.plugInvalidTimeout"
  | "errors.plugNotFound"
  | "errors.plugExists"
  | "errors.plugNotLinked"
  | "errors.plugAuthFailed"
  | "errors.plugCredentialMismatch"
  | "errors.plugCompatibilityDisabled"
  | "errors.plugLocked"
  | "errors.plugUnsupportedDevice"
  | "errors.plugIdentityUnverified"
  | "errors.plugIdentityMismatch"
  | "errors.plugUnsupportedProtocol"
  | "errors.plugUnreachable"
  | "errors.plugDeviceRejected"
  | "errors.plugTimeout"
  | "errors.plugPowerUnconfirmed"
  | "errors.plugPowerMismatch"
  | "errors.plugProfileChanged"
  | "errors.plugPasswordUnavailable"
  | "errors.plugKeychainFailed"
  | "errors.plugConfigUnwritable"
  | "errors.plugConfigUnreadable"
  | "errors.plugInvalidHost"
  | "errors.plugMissingName"
  | "errors.plugInvalidName"
  | "errors.plugInvalidTarget"
  | "errors.internalError"
  | "nav.selectPrinter"
  | "nav.groupSections"
  | "status.idle"
  | "status.onlineIdle"
  | "status.onlineBusy"
  | "status.synchronizing"
  | "status.reconnecting"
  | "status.offlineLabel"
  | "status.errorLabel"
  | "status.busyLabel"
  | "control.printerActions"
  | "control.signalExcellent"
  | "control.signalGood"
  | "control.signalWeak"
  | "control.signalNone"
  | "control.unavailableTitle"
  | "control.unavailableDescription"
  | "control.checkKeychain"
  | "control.keychainAvailable"
  | "control.awaitingTitle"
  | "control.awaitingDescription"
  | "control.presets"
  | "control.presetOff"
  | "control.presetApplied"
  | "control.presetCooling"
  | "control.refreshConnection"
  | "control.reconnecting"
  | "control.faults"
  | "control.faultUnrecoverable"
  | "control.faultSeverityError"
  | "control.faultSeverityWarning"
  | "control.faultSeverityInfo"
  | "control.faultGuide"
  | "control.currentJob"
  | "control.complete"
  | "control.preparing"
  | "control.remaining"
  | "control.almostComplete"
  | "control.timeUnavailable"
  | "control.layer"
  | "control.plateOf"
  | "control.plate"
  | "control.cancelRequested"
  | "control.jobPaused"
  | "control.jobResumed"
  | "control.chamber"
  | "control.decreaseTemp"
  | "control.increaseTemp"
  | "control.setTemp"
  | "control.fans"
  | "control.fanPartCooling"
  | "control.fanAuxiliary"
  | "control.fanHeatbreak"
  | "control.fanHotend"
  | "control.fanExhaust"
  | "control.fanChamber"
  | "control.fanMainboard"
  | "control.fanHeat"
  | "control.fanHotendSecondary"
  | "control.fanAuxiliarySecondary"
  | "control.fanPower"
  | "control.lights"
  | "control.lamp"
  | "control.workLight"
  | "control.chamberLight"
  | "control.auxLight"
  | "control.lightOn"
  | "control.lightOff"
  | "control.lightFlashing"
  | "control.lightUnknown"
  | "control.nozzleLeft"
  | "control.nozzleRight"
  | "control.telemetryOnly"
  | "control.availableWhenIdle"
  | "control.stepSize"
  | "control.feedRate"
  | "control.homingStarted"
  | "control.moved"
  | "control.jogUnsupported"
  | "control.jogAxis"
  | "control.fanSet"
  | "control.lightSet"
  | "control.speedProfile"
  | "control.speedSilent"
  | "control.speedStandard"
  | "control.speedSport"
  | "control.speedLudicrous"
  | "control.speedSet"
  | "control.fanAuto"
  | "control.fanOff"
  | "control.airductMode"
  | "control.airductCooling"
  | "control.airductHeating"
  | "control.airductFullCooling"
  | "control.airductFilter"
  | "control.airductPrinting"
  | "control.airductSet"
  | "control.extruder"
  | "control.extruderLeft"
  | "control.extruderRight"
  | "control.extruderSelected"
  | "control.extrude"
  | "control.retract"
  | "control.extruded"
  | "control.extrudeNeedsHeat"
  | "control.extruderLocked"
  | "control.extruderUnknown"
  | "control.nozzleUnavailable"
  | "control.rackPosition"
  | "control.hotends"
  | "control.rackRowA"
  | "control.rackRowB"
  | "control.rackHome"
  | "control.rackBusy"
  | "control.rackReadAll"
  | "control.rackReading"
  | "control.rackMoveTitle"
  | "control.rackMoveDescription"
  | "control.rackMoveConfirm"
  | "control.rackSent"
  | "control.hotendEmpty"
  | "control.hotendUnknown"
  | "control.hotendError"
  | "control.hotendUsed"
  | "control.flowStandard"
  | "control.flowHighFlow"
  | "control.flowUFlow"
  | "control.flowEFlow"
  | "control.materialStainlessSteel"
  | "control.materialHardenedSteel"
  | "control.materialTungstenCarbide"
  | "control.emergencyStopSent"
  | "control.observedAt"
  | "control.observedAtTitle"
  | "firmware.title"
  | "firmware.description"
  | "firmware.backToPrinters"
  | "firmware.available"
  | "firmware.current"
  | "firmware.unknown"
  | "firmware.unsupported"
  | "firmware.checkAgain"
  | "firmware.checkPublicCatalogue"
  | "firmware.modelRequired"
  | "firmware.checking"
  | "firmware.checkFailed"
  | "firmware.klipperScope"
  | "firmware.printerFirmware"
  | "firmware.accessoryFirmware"
  | "firmware.module.printer"
  | "firmware.module.mainBoard"
  | "firmware.module.motionController"
  | "firmware.module.motionSubController"
  | "firmware.module.toolhead"
  | "firmware.module.extensionBoard"
  | "firmware.module.amsHub"
  | "firmware.module.hotend"
  | "firmware.module.rackHotend"
  | "firmware.module.ams"
  | "firmware.module.amsLite"
  | "firmware.module.ams2Pro"
  | "firmware.module.amsHt"
  | "firmware.printerSoftware"
  | "firmware.installed"
  | "firmware.advertised"
  | "firmware.required"
  | "firmware.lastChecked"
  | "firmware.stale"
  | "firmware.updateAvailable"
  | "firmware.requiredUpdate"
  | "firmware.assessment"
  | "firmware.assessmentRequired"
  | "firmware.assessmentDeviceCatalogue"
  | "firmware.assessmentPublicRelease"
  | "firmware.assessmentConfirmed"
  | "firmware.assessmentCurrent"
  | "firmware.assessmentConflict"
  | "firmware.assessmentUnknown"
  | "firmware.sourcePrinter"
  | "firmware.sourceDeviceCatalogue"
  | "firmware.sourcePublicStable"
  | "firmware.deviceCatalogue"
  | "firmware.publicStable"
  | "firmware.modules"
  | "firmware.evidence"
  | "firmware.comparable"
  | "firmware.noComparable"
  | "firmware.sourceSuccess"
  | "firmware.sourceEmpty"
  | "firmware.sourceFailed"
  | "firmware.sourceDisabled"
  | "firmware.sourceUnsupported"
  | "camera.title"
  | "camera.live"
  | "camera.snapshotLabel"
  | "camera.loading"
  | "camera.refresh"
  | "camera.snapshot"
  | "camera.maximize"
  | "camera.exitFullscreen"
  | "camera.unavailable"
  | "camera.checkConnection"
  | "camera.checkCameraConnection"
  | "camera.refreshFeed"
  | "camera.restored"
  | "camera.snapshotSaved"
  | "camera.transport.webrtc"
  | "camera.transport.webcodecs"
  | "camera.transport.mjpeg"
  | "settingsView.cameraPlayback"
  | "settingsView.ipCamera"
  | "settingsView.driver"
  | "settingsView.linkedPrinters"
  | "settingsView.cameraStreams"
  | "settingsView.cameraStreamValue"
  | "materials.title"
  | "materials.externalSpool"
  | "materials.slotExternal"
  | "materials.active"
  | "materials.ready"
  | "materials.humidity"
  | "materials.humidityIndex"
  | "materials.empty"
  | "materials.unknownFilament"
  | "materials.presenceUnknown"
  | "materials.approximate"
  | "materials.externalHolder"
  | "materials.temperature"
  | "materials.colorLabel"
  | "materials.color.unknown"
  | "materials.color.black"
  | "materials.color.white"
  | "materials.color.gray"
  | "materials.color.red"
  | "materials.color.orange"
  | "materials.color.yellow"
  | "materials.color.green"
  | "materials.color.lime"
  | "materials.color.cyan"
  | "materials.color.teal"
  | "materials.color.blue"
  | "materials.color.purple"
  | "materials.color.magenta"
  | "materials.color.pink"
  | "materials.color.brown"
  | "drying.actions"
  | "drying.dry"
  | "drying.start"
  | "drying.stop"
  | "drying.temperature"
  | "drying.hours"
  | "drying.remaining"
  | "drying.target"
  | "drying.started"
  | "drying.stopped"
  | "drying.startTitle"
  | "drying.startDescription"
  | "drying.startConfirm"
  | "drying.stopTitle"
  | "drying.stopDescription"
  | "drying.stopConfirm"
  | "drying.status.off"
  | "drying.status.checking"
  | "drying.status.drying"
  | "drying.status.cooling"
  | "drying.status.stopping"
  | "drying.status.error"
  | "drying.status.heatOutOfControl"
  | "drying.status.unknown"
  | "drying.blocked.printer_busy"
  | "drying.blocked.insufficient_power"
  | "drying.blocked.ams_busy"
  | "drying.blocked.filament_at_outlet"
  | "drying.blocked.already_starting"
  | "drying.blocked.unsupported_in_2d_mode"
  | "drying.blocked.already_drying"
  | "drying.blocked.firmware_upgrading"
  | "drying.blocked.external_power_required"
  | "drying.blocked.unknown"
  | "printersView.title"
  | "printersView.description"
  | "printersView.discover"
  | "printersView.totalPrinters"
  | "printersView.online"
  | "printersView.printingNow"
  | "printersView.emptyTitle"
  | "printersView.emptyDescription"
  | "printersView.scan"
  | "printersView.removePrinter"
  | "printersView.serialHidden"
  | "printersView.showSerialNamed"
  | "printersView.hideSerialNamed"
  | "printersView.status"
  | "printersView.host"
  | "printersView.discoveredHost"
  | "printersView.useDiscoveredHost"
  | "printersView.editPrinter"
  | "printersView.firmware"
  | "printersView.tlsVerification"
  | "printersView.openControl"
  | "printersView.refreshCertificate"
  | "printersView.refreshCertificateNamed"
  | "printersView.addAnother"
  | "printersView.scanComplete"
  | "printersView.discovered"
  | "printersView.unknownModel"
  | "printersView.modelName"
  | "printersView.removed"
  | "printersView.tlsRefreshRequested"
  | "printersView.scanning"
  | "settingsView.description"
  | "settingsView.notifications"
  | "settingsView.firmwareSources"
  | "settingsView.publicFirmwareCatalogue"
  | "settingsView.publicFirmwareCatalogueDescription"
  | "settingsView.notifyDrying"
  | "settingsView.notifyDryingDescription"
  | "settingsView.notifyComplete"
  | "settingsView.notifyCompleteDescription"
  | "settingsView.notifyFailure"
  | "settingsView.notifyFailureDescription"
  | "settingsView.notifyDisconnected"
  | "settingsView.notifyDisconnectedDescription"
  | "settingsView.slicers"
  | "settingsView.noSlicers"
  | "settingsView.slicerName"
  | "settingsView.slicerPath"
  | "settingsView.slicerPathPlaceholder"
  | "settingsView.browse"
  | "settingsView.addSlicer"
  | "settingsView.slicerNameRequired"
  | "settingsView.slicerPathRequired"
  | "settingsView.removeSlicer"
  | "settingsView.removeNamedSlicer"
  | "settingsView.slicerRemoveTitle"
  | "settingsView.slicerRemoveDescription"
  | "settingsView.slicerRemoveConfirm"
  | "settingsView.appearance"
  | "settingsView.theme"
  | "settingsView.themeSystem"
  | "settingsView.themeLight"
  | "settingsView.themeDark"
  | "settingsView.about"
  | "settingsView.license"
  | "settingsView.source"
  | "settingsView.sourceLink"
  | "settingsView.icon"
  | "settingsView.iconCredit"
  | "settingsView.bambuCompatibility"
  | "settingsView.model"
  | "settingsView.authorization"
  | "settingsView.cameraTransport"
  | "settingsView.storageTransport"
  | "settingsView.firmwareModules"
  | "settingsView.quirks"
  | "settingsView.active"
  | "settingsView.none"
  | "settingsView.version"
  | "settingsView.platform"
  | "settingsView.profiles"
  | "settingsView.monitor"
  | "settingsView.monitorValue"
  | "filesView.title"
  | "filesView.description"
  | "filesView.upload"
  | "filesView.up"
  | "filesView.changeFolder"
  | "filesView.breadcrumb"
  | "filesView.search"
  | "filesView.previewUnavailable"
  | "filesView.previewLoading"
  | "filesView.openPreview"
  | "filesView.filteredBy"
  | "filesView.clearSearch"
  | "filesView.sortBy"
  | "filesView.sortName"
  | "filesView.sortSize"
  | "filesView.sortModified"
  | "filesView.sortAscending"
  | "filesView.sortDescending"
  | "filesView.folder"
  | "filesView.moreActions"
  | "filesView.openWith"
  | "filesView.deleteTitle"
  | "filesView.deleteDescription"
  | "filesView.deleteConfirm"
  | "filesView.deleted"
  | "filesView.printerDeleteTitle"
  | "filesView.printerDeleteDescription"
  | "filesView.printerDeleteConfirm"
  | "filesView.printerDeleted"
  | "filesView.printerDeleteNamed"
  | "filesView.openingIn"
  | "filesView.sentToPrinter"
  | "filesView.downloaded"
  | "filesView.sendToPrinter"
  | "filesView.send"
  | "filesView.copiedToPrinter"
  | "filesView.replaceOnPrinterTitle"
  | "filesView.replaceOnPrinterDescription"
  | "filesView.replaceOnPrinterConfirm"
  | "filesView.cancelDownload"
  | "filesView.downloadCanceled"
  | "filesView.downloadFile"
  | "filesView.downloadingPercent"
  | "filesView.downloadNamed"
  | "filesView.printFile"
  | "filesView.printNamed"
  | "filesView.type"
  | "filesView.size"
  | "filesView.modified"
  | "filesView.name"
  | "filesView.actions"
  | "filesView.emptyTitle"
  | "filesView.emptyDescription"
  | "filesView.dragDrop"
  | "filesView.printer"
  | "filesView.displayName"
  | "filesView.plate"
  | "filesView.noPrinters"
  | "filesView.printerOffline"
  | "filesView.uploadedTo"
  | "filesView.uploadedToPrinter"
  | "filesView.notSupported"
  | "common.delete"
  | "common.enabled"
  | "common.disabled"
  | "common.moreActions"
  | "common.closePanel"
  | "confirm.cancelTitle"
  | "confirm.cancelDescription"
  | "confirm.cancelConfirm"
  | "confirm.stopTitle"
  | "confirm.stopDescription"
  | "confirm.stopConfirm"
  | "errors.unknown"
  | "errors.configUnreadable"
  | "errors.configUnwritable"
  | "errors.discoveryFailed"
  | "errors.monitorUnavailable"
  | "errors.networkUnavailable"
  | "errors.unsupportedOnAndroid"
  | "network.permissionTitle"
  | "network.permissionDescription"
  | "network.allow"
  | "notificationAccess.foreground"
  | "notificationAccess.ask"
  | "notificationAccess.allow"
  | "notificationAccess.settings"
  | "notificationAccess.openSettings"
  | "errors.profileNotFound"
  | "errors.profileInvalid"
  | "errors.profileExists"
  | "errors.profileMissingName"
  | "errors.profileInvalidName"
  | "errors.profileInvalidHost"
  | "errors.profileInvalidAccessCode"
  | "errors.profileInvalidFingerprint"
  | "errors.profileMissingAccessCode"
  | "errors.accessCodeUnavailable"
  | "errors.keychainFailed"
  | "errors.keychainUnavailable"
  | "errors.tlsCredentialsUnavailable"
  | "errors.tlsUnconfirmed"
  | "errors.actionUnconfirmed"
  | "errors.actionUnsupported"
  | "errors.jobFileMissing"
  | "errors.jobFileInvalid"
  | "errors.temperatureTargetMissing"
  | "errors.driverUnsupported"
  | "errors.firmwareRefreshRejected"
  | "errors.printerAuthFailed"
  | "errors.printerSigningRequired"
  | "errors.printerAuthorizationConflict"
  | "errors.printerTimeout"
  | "errors.printerOperationFailed"
  | "errors.printerFileExists"
  | "errors.fileDestinationDamaged"
  | "errors.transferCanceled"
  | "errors.transferFinishing"
  | "errors.printerWrongState"
  | "errors.cameraAccessCodeUnavailable"
  | "errors.cameraTlsFailed"
  | "errors.cameraPreviewUnavailable"
  | "errors.cameraInvalidUsername"
  | "errors.cameraInvalidPassword"
  | "errors.cameraInvalidPort"
  | "errors.cameraInvalidTimeout"
  | "errors.cameraNotFound"
  | "errors.cameraExists"
  | "errors.cameraNotLinked"
  | "errors.cameraAuthFailed"
  | "errors.cameraDigestRequired"
  | "errors.cameraUnreachable"
  | "errors.cameraTimeout"
  | "errors.cameraUnsupportedCodec"
  | "errors.cameraPasswordUnavailable"
  | "errors.preferencesUnreadable"
  | "errors.preferencesUnwritable"
  | "errors.slicerNameMissing"
  | "errors.slicerPathMissing"
  | "errors.slicerAlreadyExists"
  | "errors.slicerNotFound"
  | "errors.thumbnailUnsupported"
  | "errors.thumbnailTooLarge"
  | "errors.thumbnailInvalid"
  | "errors.slicerLaunchFailed"
  | "errors.jogTargetMissing"
  | "errors.fileDestinationUnwritable"
  | "errors.fileIntegrityFailed"
  | "errors.libraryUnavailable"
  | "errors.libraryPathInvalid"
  | "operations.operation"
  | "operations.status"
  | "operations.fileList"
  | "operations.jobStart"
  | "operations.jobPause"
  | "operations.jobResume"
  | "operations.jobCancel"
  | "operations.emergencyStop"
  | "operations.cameraSnapshot"
  | "operations.cameraStream"
  | "operations.temperatureSet"
  | "operations.fanSet"
  | "operations.motionHome"
  | "operations.motionJog"
  | "operations.lightSet"
  | "operations.speedSet"
  | "operations.amsDrying"
  | "operations.fileDownload"
  | "operations.fileUpload"
  | "operations.verification"
  | "printerState.idle"
  | "printerState.printing"
  | "printerState.paused"
  | "printerState.error"
  | "printerState.unknown"
  | "status.unknownLabel"
  | "printersView.tlsVerified"
  | "printersView.tlsDisabled"
  | "settingsView.presets"
  | "settingsView.presetsDescription"
  | "settingsView.presetName"
  | "settingsView.presetNozzle"
  | "settingsView.presetBed"
  | "settingsView.addPreset"
  | "settingsView.removePreset"
  | "settingsView.removeNamedPreset"
  | "settingsView.noPresets"
  | "settingsView.restorePresets"
  | "settingsView.presetRestoreTitle"
  | "settingsView.presetRestoreDescription"
  | "settingsView.presetNameRequired"
  | "settingsView.presetNameTooLong"
  | "settingsView.presetNozzleInvalid"
  | "settingsView.presetBedInvalid"
  | "settingsView.presetRemoveTitle"
  | "settingsView.presetRemoveDescription"
  | "settingsView.presetRemoveConfirm";

type Messages = Record<MessageKey, string>;

const messages: Record<Locale, Messages> = {
  en: {
    "app.eyebrow": "LOCAL-FIRST PRINT CONTROL",
    "app.title": "MELT",
    "app.status": "Application status: {status}",
    "app.locale": "Language",
    "app.english": "English",
    "app.portuguese": "Português (Brasil)",
    "status.connecting": "Connecting",
    "status.ready": "ready",
    "status.offline": "offline",
    "workspace.eyebrow": "RUST + TAURI V2",
    "workspace.title": "Desktop control is coming online.",
    "workspace.description": "The Tauri shell reads your local printer configuration through the shared Rust core.",
    "workspace.configured": "Configured",
    "workspace.printer": "printer",
    "workspace.printers": "printers",
    "workspace.core": "Core",
    "workspace.coreValue": "Shared Rust domain",
    "workspace.gui": "GUI",
    "workspace.guiValue": "Vue desktop surface",
    "workspace.monitoring": "Live local monitoring",
    "profiles.label": "Configured printer profiles",
    "profiles.select": "Open",
    "profiles.remove": "Remove",
    "profiles.add": "Add printer",
    "profiles.save": "Save changes",
    "profiles.empty": "No printers configured yet. Add one with the headless CLI while the setup flow is migrated.",
    "profiles.loading": "Loading local printer profiles…",
    "profiles.error": "We could not load your printer profiles.",
    "common.retry": "Retry",
    "common.refreshFailed": "Couldn't refresh: {reason}",
    "common.close": "Close",
    "common.cancel": "Cancel",
    "common.removing": "Removing…",
    "common.adding": "Verifying…",
    "common.saving": "Saving…",
    "common.loading": "Loading…",
    "footer.starting": "Starting core…",
    "footer.private": "no cloud · no telemetry",
    "drivers.title": "Available printer drivers",
    "drivers.description": "This desktop process invokes the Rust core directly; it does not run a local server.",
    "drivers.empty": "No drivers are registered.",
    "removal.title": "Remove {name}?",
    "removal.description": "This removes the local profile and its stored credentials. The printer itself is not changed.",
    "removal.confirm": "Remove profile",
    "removal.error": "We could not remove this profile.",
    "addition.title": "Add a printer",
    "addition.description": "The printer must respond before its local profile is saved.",
    "addition.name": "Profile name",
    "addition.driver": "Driver",
    "addition.host": "Host or base URL",
    "addition.serial": "Serial number",
    "addition.model": "Printer model",
    "addition.modelPending": "Identified on connection",
    "addition.modelHint": "Detected from the printer; not editable.",
    "addition.timeout": "Connection timeout",
    "addition.timeoutHint": "Use a positive whole number followed by ms, s, m, or h, e.g. 1500ms or 10s.",
    "addition.timeoutInvalid": "Enter a valid positive duration, e.g. 10s.",
    "addition.accessCode": "Access code",
    "addition.accessCodeKeep": "Access code (leave blank to keep existing)",
    "addition.insecure": "Accept an untrusted TLS certificate",
    "addition.confirm": "Verify and save",
    "addition.error": "We could not save this profile.",
    "addition.discover": "Find Bambu printers on this network",
    "addition.useDiscovery": "Use this printer",
    "addition.discardTitle": "Discard printer changes?",
    "addition.discardDescription": "The profile information you entered will be lost.",
    "addition.discardConfirm": "Discard changes",
    "tls.title": "TLS certificate",
    "tls.description": "Capture and review the printer certificate before replacing its local pin.",
    "tls.refresh": "Capture new certificate",
    "tls.confirmTitle": "Replace the TLS pin for {name}?",
    "tls.confirmDescription": "Review this fingerprint before replacing the stored pin. The printer receives no command.",
    "tls.confirm": "Capture and replace pin",
    "dashboard.emptyTitle": "Choose a printer to begin.",
    "dashboard.emptyDescription": "Add a local printer profile, then select it to inspect only the capabilities its driver can safely provide.",
    "dashboard.title": "Live workspace",
    "dashboard.refresh": "Refresh now",
    "dashboard.refreshing": "Refreshing…",
    "dashboard.state": "State",
    "dashboard.job": "Job",
    "dashboard.progress": "Progress",
    "dashboard.noJob": "No active print",
    "dashboard.temperature": "Temperatures",
    "dashboard.cameraUnavailable": "Camera media is unavailable until this driver has a verified camera transport.",
    "dashboard.cameraPreview": "Camera preview is not running.",
    "dashboard.cameraStream": "Start live view",
    "dashboard.cameraSnapshot": "Capture snapshot",
    "dashboard.files": "Printer files",
    "dashboard.loadFiles": "Load files",
    "dashboard.noFiles": "No files reported in the gcodes root.",
    "dashboard.fileCount": "{count} file entries",
    "dashboard.moreFiles": "{count} more on the printer — open Files",
    "dashboard.jobs": "Print controls",
    "dashboard.print": "Print",
    "dashboard.pause": "Pause",
    "dashboard.resume": "Resume",
    "dashboard.cancel": "Cancel print",
    "dashboard.emergency": "Emergency stop",
    "dashboard.actionError": "The printer action was not sent.",
    "dashboard.monitoring": "Configured printer monitor · 5 second local refresh",
    "dashboard.monitoringError": "No live status",
    "dashboard.cliOnly": "File transfer and advanced motion remain available from the CLI until native file selection is integrated.",
    "dashboard.nozzle": "Nozzle",
    "dashboard.bed": "Bed",
    "dashboard.decrease": "Decrease",
    "dashboard.increase": "Increase",
    "dashboard.fan": "Part cooling fan",
    "dashboard.motion": "Motion",
    "dashboard.home": "Home all axes",
    "job.title": "{action} this print?",
    "job.description": "This sends a state-changing command to the selected local printer.",
    "job.confirm": "Confirm action",
    "job.error": "The printer action failed.",
    "common.sending": "Sending…",
    "diagnostics.title": "Redacted diagnostics",
    "diagnostics.description": "This report excludes printer names, hosts, serial numbers, credentials, local paths, and protocol content.",
    "diagnostics.redacted": "Identifiers are redacted by default.",
    "diagnostics.noReport": "No diagnostic report is available.",
    "diagnostics.open": "Diagnostics",
    "nav.ariaLabel": "Workspace navigation",
    "nav.printers": "Printers",
    "nav.settings": "Configuration",
    "nav.files": "Files",
    "nav.cameras": "Cameras",
    "camerasView.description": "IP cameras that printers can show instead of their built-in camera.",
    "camerasView.add": "Add camera",
    "camerasView.edit": "Edit camera",
    "camerasView.actions": "Camera actions",
    "camerasView.remove": "Remove camera",
    "camerasView.empty": "No cameras yet",
    "camerasView.emptyHint": "Add a Tapo camera to watch a printer from another angle.",
    "camerasView.formDescription": "Melt connects to the camera to check these settings before saving.",
    "camerasView.username": "Camera Account username",
    "camerasView.password": "Camera Account password",
    "camerasView.passwordKeep": "Camera Account password (leave blank to keep existing)",
    "camerasView.rtspPort": "RTSP port",
    "camerasView.printers": "Linked printers",
    "camerasView.printersHint": "A linked printer can switch its camera card to this camera.",
    "camerasView.notLinked": "Not linked",
    "camerasView.connectionHint": "Use the Camera Account from the Tapo app, not your cloud login. Turn on Third-Party Compatibility if your firmware has it, turn privacy mode off, and close other viewers if the stream limit is reached.",
    "camerasView.saved": "Camera saved",
    "camerasView.removed": "Camera removed",
    "camerasView.passwordNotDeleted": "Camera removed, but its password could not be deleted from the keychain.",
    "camerasView.removeTitle": "Remove {name}?",
    "camerasView.removeDescription": "This removes the camera, its stored password, and its printer links. The camera itself is not changed.",
    "camerasView.quality": "Stream quality",
    "camerasView.qualityHigh": "High",
    "camerasView.qualityLow": "Low",
    "camerasView.feed": "Camera feed",
    "camerasView.builtInFeed": "Built-in camera",
    "nav.plugs": "Smart plugs",
    "plugsView.description": "Smart plugs that power printers and cameras. Melt reads each relay and can switch it on or off.",
    "plugsView.add": "Add smart plug",
    "plugsView.edit": "Edit smart plug",
    "plugsView.actions": "Smart plug actions",
    "plugsView.remove": "Remove smart plug",
    "plugsView.empty": "No smart plugs yet",
    "plugsView.emptyHint": "Add a Tapo P110 to see and control the power of a printer or camera.",
    "plugsView.formDescription": "Melt connects to the plug to check these settings before saving.",
    "plugsView.username": "TP-Link account email",
    "plugsView.host": "Host or IP address",
    "plugsView.nameHint": "Letters, numbers, dots, dashes and underscores; no spaces. Stored in lowercase.",
    "plugsView.password": "TP-Link account password",
    "plugsView.passwordKeep": "TP-Link account password (leave blank to keep existing)",
    "plugsView.printers": "Powered printers",
    "plugsView.cameras": "Powered cameras",
    "plugsView.attachmentsHint": "Choose what loses power when this plug is switched off.",
    "plugsView.attachedNone": "Nothing attached",
    "plugsView.connectionHint": "Use your TP-Link account email and password, the same ones as in the Tapo app. In the Tapo app, turn on Third-Party Compatibility for the plug. Melt talks to the plug directly on your network.",
    "plugsView.saved": "Smart plug saved",
    "plugsView.removed": "Smart plug removed",
    "plugsView.passwordNotDeleted": "Smart plug removed, but its password could not be deleted from the keychain.",
    "plugsView.attachmentsFailed": "Plug saved, but some attachments could not be updated.",
    "plugsView.removeTitle": "Remove {name}?",
    "plugsView.removeDescription": "This removes the smart plug, its stored password, and its printer and camera attachments. The plug itself is not changed and keeps its current power state.",
    "plugsView.relayOn": "Relay on",
    "plugsView.relayOff": "Relay off",
    "plugsView.relayUnknown": "Relay unknown",
    "plugsView.lastKnown": "Last known: {state}",
    "plugsView.stale": "stale",
    "plugsView.observed": "Observed {time}",
    "plugsView.power": "{watts} W",
    "plugsView.noReading": "Waiting for the first reading",
    "plugsView.connection.unknown": "Not checked yet",
    "plugsView.connection.online": "Connected",
    "plugsView.connection.unreachable": "Unreachable",
    "plugsView.connection.authFailed": "Sign-in failed",
    "plugControl.editCredentials": "Edit credentials",
    "plugsView.connection.locked": "Locked out",
    "plugsView.connection.unsupported": "Unsupported device",
    "plugControl.on": "Turn on",
    "plugControl.off": "Turn off",
    "plugControl.turnOnLabel": "Turn on {name}",
    "plugControl.turnOffLabel": "Turn off {name}",
    "plugControl.offTitle": "Turn off {name}?",
    "plugControl.offDescription": "This cuts power immediately and does not stop anything gracefully. Printers: {printers}. Cameras: {cameras}.",
    "plugControl.none": "none",
    "plugControl.working": "Waiting for the plug to confirm...",
    "plugControl.checkStatus": "Check status",
    "plugControl.checkStatusLabel": "Check status of plug {name}",
    "plugControl.activity.printing": "printing",
    "plugControl.activity.paused": "paused",
    "plugControl.activity.heating": "heating",
    "plugControl.activity.drying": "drying",
    "errors.plugInvalidUsername": "Enter the TP-Link account email, without quotes or control characters.",
    "errors.plugInvalidPassword": "The password must not be empty or contain control characters.",
    "errors.plugInvalidTimeout": "Smart plug timeout is invalid. Use a duration like 10s.",
    "errors.plugNotFound": "Smart plug not found.",
    "errors.plugExists": "A smart plug with this name already exists.",
    "errors.plugNotLinked": "This smart plug is not attached to that printer or camera.",
    "errors.plugAuthFailed": "The plug rejected the TP-Link account email or password. Melt will not retry on its own; check them and try again.",
    "errors.plugCredentialMismatch": "This plug rejected the account credentials, although another plug may accept them. Check the exact email case. If they work on another plug, reset this plug and re-add it in the Tapo app using Bluetooth setup with every other Tapo device powered off.",
    "errors.plugCompatibilityDisabled": "The plug refused the connection. Turn on Third-Party Compatibility for it in the Tapo app.",
    "errors.plugLocked": "The plug has temporarily locked out sign-ins after failed attempts. Wait a few minutes, then try again.",
    "errors.plugUnsupportedDevice": "This device is not a supported smart plug. Only the Tapo P110 is supported.",
    "errors.plugIdentityUnverified": "This plug's identity has not been verified. Check its address, then edit the plug and enter its password to verify it before switching power.",
    "errors.plugIdentityMismatch": "This address belongs to a different plug. Check the address of the original plug before switching power.",
    "errors.plugUnsupportedProtocol": "The plug uses a protocol Melt does not support.",
    "errors.plugUnreachable": "Cannot reach the smart plug. Check that it is powered and on the same network.",
    "errors.plugDeviceRejected": "The plug refused the request. If it was a switch command, it was not applied.",
    "errors.plugTimeout": "The smart plug did not respond in time.",
    "errors.plugPowerUnconfirmed": "Melt could not confirm the relay state after sending the command. Check the plug before trying again.",
    "errors.plugPowerMismatch": "The plug answered with a different relay state than requested.",
    "errors.plugProfileChanged": "This smart plug has changed. Reload it and review its settings and attachments before trying again.",
    "errors.plugPasswordUnavailable": "The stored smart plug password is unavailable. Edit the plug and enter it again.",
    "errors.plugKeychainFailed": "Melt cannot access your system keychain, so it cannot read or save the smart plug password. Unlock your keychain and try again.",
    "errors.plugConfigUnwritable": "Unable to save the smart plug configuration.",
    "errors.plugConfigUnreadable": "Unable to read the smart plug configuration.",
    "errors.plugInvalidHost": "That smart plug host is not valid.",
    "errors.plugMissingName": "Enter a name for the smart plug.",
    "errors.plugInvalidName": "Smart plug names can use letters, numbers, dots, dashes and underscores, with no spaces (for example dakota-p110).",
    "errors.plugInvalidTarget": "Choose exactly one printer or camera.",
    "errors.internalError": "An internal error occurred. Try again.",
    "nav.groupSections": "Sections",
    "nav.selectPrinter": "Select printer",
    "status.idle": "Idle",
    "status.onlineIdle": "Online · idle",
    "status.onlineBusy": "Online · busy",
    "status.synchronizing": "Synchronizing",
    "status.reconnecting": "Reconnecting",
    "status.offlineLabel": "Offline",
    "status.errorLabel": "Error",
    "status.busyLabel": "Busy",
    "control.printerActions": "Printer actions",
    "control.signalExcellent": "Excellent signal",
    "control.signalGood": "Good signal",
    "control.signalWeak": "Weak signal",
    "control.signalNone": "No signal",
    "control.unavailableTitle": "Printer unavailable",
    "control.unavailableDescription": "Melt cannot reach this printer right now. Check the printer connection and try again.",
    "control.checkKeychain": "Check keychain",
    "control.keychainAvailable": "Keychain is available. Retry the printer connection.",
    "control.awaitingTitle": "Waiting for the first status sample",
    "control.awaitingDescription": "Melt is establishing the printer heartbeat. Telemetry appears as soon as a sample arrives.",
    "control.presets": "Material presets",
    "control.presetOff": "Cool down",
    "control.presetApplied": "{name} targets requested",
    "control.presetCooling": "Cool down requested",
    "control.refreshConnection": "Refresh connection",
    "control.reconnecting": "Trying to reconnect to printer",
    "control.faults": "Printer alerts",
    "control.faultUnrecoverable": "not recoverable",
    "control.faultSeverityError": "Action required",
    "control.faultSeverityWarning": "Attention",
    "control.faultSeverityInfo": "Status",
    "control.faultGuide": "Troubleshooting guide",
    "control.currentJob": "Current job",
    "control.complete": "{percent}% complete",
    "control.preparing": "Preparing — heating and levelling",
    "control.remaining": "{duration} left",
    "control.almostComplete": "Almost complete",
    "control.timeUnavailable": "Time estimate unavailable",
    "control.layer": "Layer {current} / {total}",
    "control.plateOf": "plate {index} of {total}",
    "control.plate": "plate {index}",
    "control.cancelRequested": "Cancel requested. Printer is finishing the current move.",
    "control.jobPaused": "Job paused",
    "control.jobResumed": "Job resumed",
    "control.chamber": "Chamber",
    "control.decreaseTemp": "Decrease {sensor} target temperature",
    "control.increaseTemp": "Increase {sensor} target temperature",
    "control.setTemp": "Target temperature for {sensor}",
    "control.fans": "Fans",
    "control.fanPartCooling": "Parts",
    "control.fanAuxiliary": "Aux",
    "control.fanHeatbreak": "Heatbreak",
    "control.fanHotend": "Hotend",
    "control.fanExhaust": "Exhaust",
    "control.fanChamber": "Chamber",
    "control.fanMainboard": "MC board",
    "control.fanHeat": "Heat",
    "control.fanHotendSecondary": "Hotend 2",
    "control.fanAuxiliarySecondary": "Auxiliary 2",
    "control.fanPower": "{fan} fan power",
    "control.lights": "Lights",
    "control.lamp": "Lamp",
    "control.workLight": "Work light",
    "control.chamberLight": "Chamber light",
    "control.auxLight": "Aux light",
    "control.lightOn": "On",
    "control.lightOff": "Off",
    "control.lightFlashing": "Flashing",
    "control.lightUnknown": "Unknown",
    "control.nozzleLeft": "Left nozzle",
    "control.nozzleRight": "Right nozzle",
    "control.telemetryOnly": "Telemetry only",
    "control.availableWhenIdle": "Available when idle",
    "control.stepSize": "Step size",
    "control.feedRate": "Feed rate",
    "control.homingStarted": "Axes homing started",
    "control.moved": "{axis} moved {distance}",
    "control.jogUnsupported": "Jogging is not supported by this driver",
    "control.jogAxis": "Jog {axis}",
    "control.fanSet": "{fan} fan set to {percent}%",
    "control.lightSet": "{light} {state}",
    "control.speedProfile": "Speed profile",
    "control.speedSilent": "Silent",
    "control.speedStandard": "Standard",
    "control.speedSport": "Sport",
    "control.speedLudicrous": "Ludicrous",
    "control.speedSet": "Speed profile set to {profile}",
    "control.fanAuto": "Auto",
    "control.fanOff": "Off",
    "control.airductMode": "Air duct mode",
    "control.airductCooling": "Cooling",
    "control.airductHeating": "Heating",
    "control.airductFullCooling": "Full cooling",
    "control.airductFilter": "Air filter",
    "control.airductPrinting": "Mode changes are unavailable while printing",
    "control.airductSet": "Air duct updated",
    "control.extruder": "Extruder",
    "control.extruderLeft": "Left",
    "control.extruderRight": "Right",
    "control.extruderSelected": "{extruder} extruder selected",
    "control.extrude": "Extrude",
    "control.retract": "Retract",
    "control.extruded": "Filament moved {distance}",
    "control.extrudeNeedsHeat": "Heat the nozzle to at least 170 °C to move filament.",
    "control.extruderLocked": "Filament controls are available when idle or paused.",
    "control.extruderUnknown": "Select a nozzle to move filament.",
    "control.nozzleUnavailable": "Waiting for the nozzle temperature.",
    "control.rackPosition": "Rack position",
    "control.hotends": "Hotend rack",
    "control.rackRowA": "Row A",
    "control.rackRowB": "Row B",
    "control.rackHome": "Home",
    "control.rackBusy": "Rack is moving",
    "control.rackReadAll": "Read all hotends",
    "control.rackReading": "Reading hotends…",
    "control.rackMoveTitle": "Move the hotend rack to {position}?",
    "control.rackMoveDescription": "The toolhead and rack on {name} may move. Keep your hands away from the chamber.",
    "control.rackMoveConfirm": "Move",
    "control.rackSent": "Hotend rack command sent",
    "control.hotendEmpty": "Empty",
    "control.hotendUnknown": "Unidentified",
    "control.hotendError": "Hotend error",
    "control.hotendUsed": "{duration} used",
    "control.flowStandard": "Standard",
    "control.flowHighFlow": "High flow",
    "control.flowUFlow": "U-flow",
    "control.flowEFlow": "E-flow",
    "control.materialStainlessSteel": "Stainless steel",
    "control.materialHardenedSteel": "Hardened steel",
    "control.materialTungstenCarbide": "Tungsten carbide",
    "control.emergencyStopSent": "Emergency stop sent",
    "control.observedAt": "{seconds}s ago",
    "control.observedAtTitle": "Age of the last reading received from the printer",
    "firmware.title": "Firmware & software",
    "firmware.description": "Compare installed versions with printer, device-catalogue, and public evidence. Melt never installs updates.",
    "firmware.backToPrinters": "Back to printers",
    "firmware.available": "Update available",
    "firmware.current": "Current",
    "firmware.unknown": "Availability unknown",
    "firmware.unsupported": "Not available",
    "firmware.checkAgain": "Refresh",
    "firmware.checkPublicCatalogue": "Also check Bambu.com",
    "firmware.modelRequired": "Set the printer model to check Bambu's public firmware catalogue. Bambu publishes firmware per model, so there is nothing to look up without one.",
    "firmware.checking": "Checking update availability…",
    "firmware.checkFailed": "The update check failed.",
    "firmware.klipperScope": "This checks Klipper software through Moonraker. Controller-board firmware is not checked.",
    "firmware.printerFirmware": "Main firmware",
    "firmware.accessoryFirmware": "Accessory firmware",
    "firmware.module.printer": "Printer firmware",
    "firmware.module.mainBoard": "Main board",
    "firmware.module.motionController": "Motion controller",
    "firmware.module.motionSubController": "Motion sub-controller",
    "firmware.module.toolhead": "Toolhead",
    "firmware.module.extensionBoard": "Extension board",
    "firmware.module.amsHub": "AMS hub",
    "firmware.module.hotend": "Hotend",
    "firmware.module.rackHotend": "Rack hotend {unit}",
    "firmware.module.ams": "AMS ({unit})",
    "firmware.module.amsLite": "AMS lite ({unit})",
    "firmware.module.ams2Pro": "AMS 2 Pro ({unit})",
    "firmware.module.amsHt": "AMS HT ({unit})",
    "firmware.printerSoftware": "Printer software",
    "firmware.installed": "Installed",
    "firmware.advertised": "Advertised",
    "firmware.required": "Required",
    "firmware.lastChecked": "Last checked {date}",
    "firmware.stale": "Stored result — confirmation is more than 24 hours old",
    "firmware.updateAvailable": "Update available",
    "firmware.requiredUpdate": "Required update",
    "firmware.assessment": "Assessment",
    "firmware.assessmentRequired": "Required update",
    "firmware.assessmentDeviceCatalogue": "Device catalogue is newer",
    "firmware.assessmentPublicRelease": "Public stable release is newer",
    "firmware.assessmentConfirmed": "Update confirmed by printer",
    "firmware.assessmentCurrent": "Current against checked sources",
    "firmware.assessmentConflict": "Sources disagree",
    "firmware.assessmentUnknown": "No newer version found",
    "firmware.sourcePrinter": "Printer advertised",
    "firmware.sourceDeviceCatalogue": "Device catalogue",
    "firmware.sourcePublicStable": "Public stable",
    "firmware.deviceCatalogue": "Device catalogue",
    "firmware.publicStable": "Public stable",
    "firmware.modules": "modules",
    "firmware.evidence": "Evidence",
    "firmware.comparable": "with evidence",
    "firmware.noComparable": "No comparable release from checked sources",
    "firmware.sourceSuccess": "checked",
    "firmware.sourceEmpty": "no comparable version",
    "firmware.sourceFailed": "unavailable",
    "firmware.sourceDisabled": "disabled",
    "firmware.sourceUnsupported": "unsupported",
    "camera.title": "Camera",
    "camera.live": "LIVE",
    "camera.snapshotLabel": "SNAPSHOT",
    "camera.loading": "LOADING…",
    "camera.refresh": "Refresh camera",
    "camera.snapshot": "Save snapshot",
    "camera.maximize": "Maximize camera",
    "camera.exitFullscreen": "Exit full screen",
    "camera.unavailable": "Camera unavailable",
    "camera.checkConnection": "Check the printer connection and try again.",
    "camera.checkCameraConnection": "Check the camera connection and try again.",
    "camera.refreshFeed": "Refresh feed",
    "camera.restored": "Camera connection restored",
    "camera.snapshotSaved": "Snapshot saved",
    "camera.transport.webrtc": "Playing the H.264 video over WebRTC.",
    "camera.transport.webcodecs": "Playing the H.264 video using WebCodecs.",
    "camera.transport.mjpeg": "Playing the video as a series of JPEG images.",
    "materials.title": "Filament spools",
    "materials.externalSpool": "External spool",
    "materials.slotExternal": "EXT",
    "materials.active": "Active",
    "materials.ready": "Ready",
    "materials.humidity": "Humidity",
    "materials.humidityIndex": "Level {index}/5 (1 dry, 5 wet)",
    "materials.empty": "Empty",
    "materials.unknownFilament": "Unknown material",
    "materials.presenceUnknown": "Physical spool presence is unknown",
    "materials.approximate": "Approximately",
    "materials.externalHolder": "External spool ({id})",
    "materials.temperature": "Temperature",
    "materials.colorLabel": "Approximate color: {name} ({hex})",
    "materials.color.unknown": "Unknown color",
    "materials.color.black": "Black",
    "materials.color.white": "White",
    "materials.color.gray": "Gray",
    "materials.color.red": "Red",
    "materials.color.orange": "Orange",
    "materials.color.yellow": "Yellow",
    "materials.color.green": "Green",
    "materials.color.lime": "Lime",
    "materials.color.cyan": "Cyan",
    "materials.color.teal": "Teal",
    "materials.color.blue": "Blue",
    "materials.color.purple": "Purple",
    "materials.color.magenta": "Magenta",
    "materials.color.pink": "Pink",
    "materials.color.brown": "Brown",
    "drying.actions": "Drying actions",
    "drying.dry": "Dry…",
    "drying.start": "Start drying",
    "drying.stop": "Stop drying",
    "drying.temperature": "Temperature",
    "drying.hours": "Duration",
    "drying.remaining": "Drying · {time} left",
    "drying.target": "target {temperature}\u00a0°C",
    "drying.started": "{unit}: drying started",
    "drying.stopped": "{unit}: drying stopped",
    "drying.startTitle": "Start drying?",
    "drying.startDescription": "{unit} will heat to {temperature} °C for {hours} h.",
    "drying.startConfirm": "Start",
    "drying.stopTitle": "Stop drying?",
    "drying.stopDescription": "{unit} will stop its drying cycle.",
    "drying.stopConfirm": "Stop",
    "drying.status.off": "Off",
    "drying.status.checking": "Checking",
    "drying.status.drying": "Drying",
    "drying.status.cooling": "Cooling",
    "drying.status.stopping": "Stopping",
    "drying.status.error": "Error",
    "drying.status.heatOutOfControl": "Heat out of control",
    "drying.status.unknown": "Unknown",
    "drying.blocked.printer_busy": "Printer is busy",
    "drying.blocked.insufficient_power": "Insufficient power",
    "drying.blocked.ams_busy": "AMS is busy",
    "drying.blocked.filament_at_outlet": "Retract filament from the AMS outlet first",
    "drying.blocked.already_starting": "Already starting",
    "drying.blocked.unsupported_in_2d_mode": "Not available in 2D mode",
    "drying.blocked.already_drying": "Already drying",
    "drying.blocked.firmware_upgrading": "AMS firmware is upgrading",
    "drying.blocked.external_power_required": "Plug in the external AMS power adapter",
    "drying.blocked.unknown": "Printer refused to start drying",
    "printersView.title": "Printer management",
    "printersView.description": "Discover and maintain the printers available on your local network.",
    "printersView.discover": "Discover printers",
    "printersView.totalPrinters": "Total printers",
    "printersView.online": "Online",
    "printersView.printingNow": "Printing now",
    "printersView.emptyTitle": "No printers connected",
    "printersView.emptyDescription": "Discover a printer on your local network to start monitoring jobs and materials.",
    "printersView.scan": "Scan local network",
    "printersView.removePrinter": "Remove printer",
    "printersView.serialHidden": "Serial number hidden",
    "printersView.showSerialNamed": "Show serial number for {name}",
    "printersView.hideSerialNamed": "Hide serial number for {name}",
    "printersView.status": "Status",
    "printersView.host": "Host",
    "printersView.discoveredHost": "Discovered host (not applied)",
    "printersView.useDiscoveredHost": "Use this address",
    "printersView.editPrinter": "Edit printer",
    "printersView.firmware": "Firmware",
    "printersView.tlsVerification": "TLS verification",
    "printersView.openControl": "Open control",
    "printersView.refreshCertificate": "Refresh certificate",
    "printersView.refreshCertificateNamed": "Refresh certificate for {name}",
    "printersView.addAnother": "Add another printer",
    "printersView.scanComplete": "Discovery scan complete",
    "printersView.discovered": "1 printer discovered",
    "printersView.unknownModel": "unrecognised model",
    "printersView.modelName": "Model name",
    "printersView.removed": "Printer removed",
    "printersView.tlsRefreshRequested": "TLS certificate refresh requested",
    "printersView.scanning": "Scanning…",
    "settingsView.description": "Choose how Melt keeps you informed and which tools are available to your team.",
    "settingsView.notifications": "Notifications",
    "settingsView.firmwareSources": "Firmware sources",
    "settingsView.publicFirmwareCatalogue": "Public Bambu catalogue",
    "settingsView.publicFirmwareCatalogueDescription": "Allow HTTPS checks of Bambu's public stable firmware pages. No cloud login or printer credentials are sent.",
    "settingsView.notifyDrying": "AMS drying complete",
    "settingsView.notifyDryingDescription": "Notify me when an AMS finishes drying filament.",
    "settingsView.notifyComplete": "Print complete",
    "settingsView.notifyCompleteDescription": "Show a notification when a print finishes.",
    "settingsView.notifyFailure": "Print failure",
    "settingsView.notifyFailureDescription": "Show a notification when a print fails or is aborted.",
    "settingsView.notifyDisconnected": "Printer disconnected",
    "settingsView.notifyDisconnectedDescription": "Show a notification when the connection is lost.",
    "settingsView.slicers": "Slicer applications",
    "settingsView.noSlicers": "No slicers configured.",
    "settingsView.slicerName": "Name",
    "settingsView.slicerPath": "Executable path",
    "settingsView.slicerPathPlaceholder": "Choose the slicer executable…",
    "settingsView.browse": "Browse…",
    "settingsView.addSlicer": "Add slicer",
    "settingsView.slicerNameRequired": "Enter a slicer name.",
    "settingsView.slicerPathRequired": "Enter the executable path.",
    "settingsView.removeSlicer": "Remove slicer",
    "settingsView.removeNamedSlicer": "Remove {name}",
    "settingsView.slicerRemoveTitle": "Remove {name}?",
    "settingsView.slicerRemoveDescription": "This removes the slicer from Melt. The application itself is not affected.",
    "settingsView.slicerRemoveConfirm": "Remove slicer",
    "settingsView.presets": "Material presets",
    "settingsView.presetsDescription": "Quick-set targets offered on the control view. Nozzle up to {nozzle} °C, bed up to {bed} °C.",
    "settingsView.presetName": "Material",
    "settingsView.presetNozzle": "Nozzle °C",
    "settingsView.presetBed": "Bed °C",
    "settingsView.addPreset": "Add preset",
    "settingsView.removePreset": "Remove preset",
    "settingsView.removeNamedPreset": "Remove preset {name}",
    "settingsView.noPresets": "No presets configured.",
    "settingsView.restorePresets": "Restore defaults",
    "settingsView.presetRestoreTitle": "Restore default presets?",
    "settingsView.presetRestoreDescription": "This replaces all your presets with the defaults and deletes any custom presets. This cannot be undone. Printer targets already set are unaffected.",
    "settingsView.presetNameRequired": "Enter a material name.",
    "settingsView.presetNameTooLong": "Use {max} characters or fewer.",
    "settingsView.presetNozzleInvalid": "Enter a whole number between 0 and {max}.",
    "settingsView.presetBedInvalid": "Enter a whole number between 0 and {max}.",
    "settingsView.presetRemoveTitle": "Remove {name}?",
    "settingsView.presetRemoveDescription": "The preset disappears from the control view. Printer targets already set are unaffected.",
    "settingsView.presetRemoveConfirm": "Remove preset",
    "settingsView.appearance": "Appearance",
    "settingsView.theme": "Theme",
    "settingsView.themeSystem": "System",
    "settingsView.themeLight": "Light",
    "settingsView.themeDark": "Dark",
    "settingsView.about": "About",
    "settingsView.license": "License",
    "settingsView.source": "Source code",
    "settingsView.sourceLink": "View source",
    "settingsView.icon": "Application icon",
    "settingsView.iconCredit": "melt by Paphada from Noun Project (CC BY 3.0)",
    "settingsView.bambuCompatibility": "Bambu compatibility",
    "settingsView.model": "Model",
    "settingsView.authorization": "Authorization",
    "settingsView.cameraTransport": "Camera transport",
    "settingsView.cameraPlayback": "Camera playback",
    "settingsView.ipCamera": "IP camera",
    "settingsView.driver": "Driver",
    "settingsView.linkedPrinters": "Linked printers",
    "settingsView.cameraStreams": "Camera streams",
    "settingsView.cameraStreamValue": "{quality} {transport} (viewers: {viewers}, reconnects: {reconnects})",
    "settingsView.storageTransport": "Storage transport",
    "settingsView.firmwareModules": "Firmware modules",
    "settingsView.quirks": "Firmware quirks",
    "settingsView.active": "Active",
    "settingsView.none": "None",
    "settingsView.version": "Version",
    "settingsView.platform": "Platform",
    "settingsView.profiles": "Profiles",
    "settingsView.monitor": "Monitor",
    "settingsView.monitorValue": "{workers} workers / {seconds}s",
    "filesView.title": "File library",
    "filesView.description": "Browse models and directories ready to organize, slice, or print.",
    "filesView.upload": "Add file",
    "filesView.up": "Up one level",
    "filesView.changeFolder": "Change folder",
    "filesView.breadcrumb": "Breadcrumb",
    "filesView.search": "Search files",
    "filesView.previewUnavailable": "3D preview unavailable",
    "filesView.previewLoading": "Loading preview…",
    "filesView.openPreview": "Preview {name}",
    "filesView.filteredBy": "Filtered by \u201c{term}\u201d · {count} shown",
    "filesView.clearSearch": "Clear search",
    "filesView.sortBy": "Sort by",
    "filesView.sortName": "Name",
    "filesView.sortSize": "Size",
    "filesView.sortModified": "Modified",
    "filesView.sortAscending": "Sort ascending",
    "filesView.sortDescending": "Sort descending",
    "filesView.folder": "Folder",
    "filesView.moreActions": "More file actions",
    "filesView.openWith": "Open with {name}",
    "filesView.deleteTitle": "Delete {name}?",
    "filesView.deleteDescription": "This permanently removes the file from this computer.",
    "filesView.deleteConfirm": "Delete file",
    "filesView.deleted": "{name} deleted",
    "filesView.printerDeleteTitle": "Delete {name} from the printer?",
    "filesView.printerDeleteDescription": "This permanently removes the file from printer storage.",
    "filesView.printerDeleteConfirm": "Delete file",
    "filesView.printerDeleted": "{name} deleted from printer",
    "filesView.printerDeleteNamed": "Delete {name} from printer",
    "filesView.openingIn": "Opening {name} in Bambu Studio",
    "filesView.sentToPrinter": "{name} sent to printer",
    "filesView.downloaded": "{name} downloaded",
    "filesView.sendToPrinter": "Send to printer",
    "filesView.send": "Send",
    "filesView.copiedToPrinter": "{name} copied to {printer}",
    "filesView.replaceOnPrinterTitle": "Replace file on printer?",
    "filesView.replaceOnPrinterDescription": "{name} is already on {printer}. Replacing it cannot be undone.",
    "filesView.replaceOnPrinterConfirm": "Replace file",
    "filesView.cancelDownload": "Cancel download of {name}",
    "filesView.downloadCanceled": "Download of {name} cancelled",
    "filesView.downloadFile": "Download file",
    "filesView.downloadingPercent": "Downloading… {percent}%",
    "filesView.downloadNamed": "Download {name}",
    "filesView.printFile": "Print file",
    "filesView.printNamed": "Print {name}",
    "filesView.type": "Type",
    "filesView.size": "Size",
    "filesView.modified": "Modified",
    "filesView.name": "Name",
    "filesView.actions": "Actions",
    "filesView.emptyTitle": "Nothing here",
    "filesView.emptyDescription": "This directory is empty.",
    "filesView.dragDrop": "or drag and drop",
    "filesView.printer": "Printer",
    "filesView.displayName": "Job name",
    "filesView.plate": "Plate",
    "filesView.noPrinters": "No printers available",
    "filesView.printerOffline": "{name} — offline",
    "filesView.uploadedTo": "File added to {directory}",
    "filesView.uploadedToPrinter": "Files uploaded to {name} · {directory}",
    "filesView.notSupported": "File browsing is not supported by this printer.",
    "common.delete": "Delete",
    "common.enabled": "Enabled",
    "common.disabled": "Disabled",
    "common.moreActions": "More actions",
    "common.closePanel": "Close panel",
    "confirm.cancelTitle": "Cancel the print on {name}?",
    "confirm.cancelDescription": "The print stops where it is and cannot be resumed. Filament already used is lost.",
    "confirm.cancelConfirm": "Cancel print",
    "confirm.stopTitle": "Emergency stop on {name}?",
    "confirm.stopDescription": "Motors and heaters are cut immediately. The printer may need a firmware restart before it accepts commands again.",
    "confirm.stopConfirm": "Stop now",
    "errors.unknown": "Something went wrong.",
    "errors.configUnreadable": "Unable to read printer configuration.",
    "errors.configUnwritable": "Unable to save printer configuration.",
    "errors.discoveryFailed": "Printer discovery failed.",
    "errors.monitorUnavailable": "Monitoring is unavailable.",
    "errors.networkUnavailable": "Melt cannot reach your local network right now.",
    "errors.unsupportedOnAndroid": "This is not available on Android yet.",
    "network.permissionTitle": "Local network access is off.",
    "network.permissionDescription": "Melt needs it to reach printers on your Wi-Fi. Saved printers stay listed, but they will not update until you allow it.",
    "network.allow": "Allow local network access",
    "notificationAccess.foreground": "Notifications arrive only while Melt is open on screen.",
    "notificationAccess.ask": "Android needs your permission to show Melt's notifications. Alerts inside Melt appear either way.",
    "notificationAccess.allow": "Allow notifications",
    "notificationAccess.settings": "Notifications are off for Melt in Android settings. Alerts inside Melt still appear.",
    "notificationAccess.openSettings": "Open Android settings",
    "errors.profileNotFound": "Printer profile not found.",
    "errors.profileInvalid": "Invalid printer profile.",
    "errors.profileExists": "A printer profile with this name already exists.",
    "errors.profileMissingName": "Enter a printer name.",
    "errors.profileInvalidName": "That printer name is not valid.",
    "errors.profileInvalidHost": "That host is not valid.",
    "errors.profileInvalidAccessCode": "That access code is not valid.",
    "errors.profileInvalidFingerprint": "That TLS fingerprint is not valid.",
    "errors.profileMissingAccessCode": "This driver requires an access code.",
    "errors.accessCodeUnavailable": "The printer access code is missing. Open printer settings and enter it again.",
    "errors.keychainFailed": "Melt cannot access your system keychain, so it cannot read this printer’s access code. Unlock your keychain, then check it and retry the connection.",
    "errors.keychainUnavailable": "Your system keychain is still locked or unavailable. Unlock it in your desktop session, then try again.",
    "errors.tlsCredentialsUnavailable": "Printer TLS credentials are unavailable.",
    "errors.tlsUnconfirmed": "Review and confirm the new TLS certificate before replacing the stored fingerprint.",
    "errors.actionUnconfirmed": "Confirm this printer action before sending it.",
    "errors.actionUnsupported": "Unsupported printer action.",
    "errors.jobFileMissing": "Choose a printer file before starting a job.",
    "errors.jobFileInvalid": "This 3MF is not sliced or does not contain a printable plate.",
    "errors.temperatureTargetMissing": "Choose a temperature target first.",
    "errors.driverUnsupported": "This driver does not support {operation}.",
    "errors.firmwareRefreshRejected": "Moonraker could not refresh update metadata while the printer or updater was busy. The previous result is still shown.",
    "errors.printerAuthFailed": "Printer authentication failed.",
    "errors.printerSigningRequired": "The printer requires signed commands for {operation}. Melt does not support signed mutations; enable Developer Mode/LAN-only mode.",
    "errors.printerAuthorizationConflict": "Conflicting printer security evidence blocks {operation}. Refresh status and inspect Compatibility diagnostics before retrying.",
    "errors.printerTimeout": "The printer timed out while {operation}.",
    "errors.printerOperationFailed": "The printer failed while {operation}.",
    "errors.printerFileExists": "A file with this name is already on the printer.",
    "errors.fileDestinationDamaged": "Saving failed, and the file you chose to replace could not be put back. Its previous contents are in your library as {detail}.",
    "errors.transferCanceled": "The download was cancelled.",
    "errors.transferFinishing": "The download is already being saved and can no longer be cancelled.",
    "errors.printerWrongState": "The printer is {state}; it does not support {operation} right now.",
    "errors.cameraAccessCodeUnavailable": "Camera authentication is unavailable.",
    "errors.cameraTlsFailed": "Camera TLS verification failed.",
    "errors.cameraPreviewUnavailable": "Camera preview is unavailable.",
    "errors.cameraInvalidUsername": "Camera username must be 1–64 characters without quotes, backslashes, or control characters.",
    "errors.cameraInvalidPassword": "Camera password must not be empty or contain control characters.",
    "errors.cameraInvalidPort": "RTSP port must be between 1 and 65535.",
    "errors.cameraInvalidTimeout": "Camera timeout is invalid. Use a duration like 10s.",
    "errors.cameraNotFound": "Camera not found.",
    "errors.cameraExists": "A camera with this name already exists.",
    "errors.cameraNotLinked": "This camera is not linked to the printer.",
    "errors.cameraAuthFailed": "Camera rejected the username or password. Use the Camera Account from the Tapo app.",
    "errors.cameraDigestRequired": "Camera offered only Basic authentication, which would send the password in clear text.",
    "errors.cameraUnreachable": "Cannot reach the camera. Check that it is on, privacy mode is off, and its stream limit is not reached.",
    "errors.cameraTimeout": "The camera did not respond in time.",
    "errors.cameraUnsupportedCodec": "Camera video is not H.264.",
    "errors.cameraPasswordUnavailable": "The stored camera password is unavailable. Edit the camera and enter it again.",
    "errors.preferencesUnreadable": "Unable to read application preferences.",
    "errors.preferencesUnwritable": "Unable to save application preferences.",
    "errors.slicerNameMissing": "Enter a slicer name.",
    "errors.slicerPathMissing": "Enter a slicer path.",
    "errors.slicerAlreadyExists": "A slicer with this name already exists.",
    "errors.slicerNotFound": "Slicer not found.",
    "errors.thumbnailUnsupported": "This file type cannot be previewed.",
    "errors.thumbnailTooLarge": "This file is too large to preview.",
    "errors.thumbnailInvalid": "This model could not be rendered.",
    "errors.slicerLaunchFailed": "Unable to open the file with that slicer.",
    "errors.jogTargetMissing": "Choose at least one axis to move first.",
    "errors.fileDestinationUnwritable": "Cannot write to the chosen destination.",
    "errors.fileIntegrityFailed": "The downloaded file did not pass its integrity check.",
    "errors.libraryUnavailable": "Unable to access your local file library.",
    "errors.libraryPathInvalid": "That file library path is not valid.",
    "operations.operation": "running this operation",
    "operations.status": "reading status",
    "operations.fileList": "listing files",
    "operations.jobStart": "starting jobs",
    "operations.jobPause": "pausing jobs",
    "operations.jobResume": "resuming jobs",
    "operations.jobCancel": "cancelling jobs",
    "operations.emergencyStop": "stopping the printer",
    "operations.cameraSnapshot": "capturing a snapshot",
    "operations.cameraStream": "streaming the camera",
    "operations.temperatureSet": "setting the temperature",
    "operations.fanSet": "setting the fan speed",
    "operations.motionHome": "homing the printer",
    "operations.motionJog": "jogging the printer",
    "operations.lightSet": "setting the light",
    "operations.speedSet": "setting the speed profile",
    "operations.amsDrying": "changing AMS drying",
    "operations.fileDownload": "downloading the file",
    "operations.fileUpload": "uploading the file",
    "operations.verification": "verifying the profile",
    "printerState.idle": "idle",
    "printerState.printing": "printing",
    "printerState.paused": "paused",
    "printerState.error": "in error",
    "printerState.unknown": "in an unknown state",
    "status.unknownLabel": "Unknown",
    "printersView.tlsVerified": "Verified",
    "printersView.tlsDisabled": "Disabled"
 },
  "pt-BR": {
    "app.eyebrow": "CONTROLE DE IMPRESSÃO LOCAL",
    "app.title": "MELT",
    "app.status": "Status da aplicação: {status}",
    "app.locale": "Idioma",
    "app.english": "English",
    "app.portuguese": "Português (Brasil)",
    "status.connecting": "Conectando",
    "status.ready": "pronto",
    "status.offline": "offline",
    "workspace.eyebrow": "RUST + TAURI V2",
    "workspace.title": "O controle desktop está entrando em operação.",
    "workspace.description": "A interface Tauri lê a configuração local de impressoras pelo núcleo Rust compartilhado.",
    "workspace.configured": "Configuradas",
    "workspace.printer": "impressora",
    "workspace.printers": "impressoras",
    "workspace.core": "Núcleo",
    "workspace.coreValue": "Domínio Rust compartilhado",
    "workspace.gui": "GUI",
    "workspace.guiValue": "Superfície desktop em Vue",
    "workspace.monitoring": "Monitoramento local ao vivo",
    "profiles.label": "Perfis de impressora configurados",
    "profiles.select": "Abrir",
    "profiles.remove": "Remover",
    "profiles.add": "Adicionar impressora",
    "profiles.save": "Salvar alterações",
    "profiles.empty": "Nenhuma impressora foi configurada. Adicione uma pela CLI enquanto o fluxo de configuração é migrado.",
    "profiles.loading": "Carregando perfis de impressora locais…",
    "profiles.error": "Não foi possível carregar seus perfis de impressora.",
    "common.retry": "Tentar novamente",
    "common.refreshFailed": "Não foi possível atualizar: {reason}",
    "common.close": "Fechar",
    "common.cancel": "Cancelar",
    "common.removing": "Removendo…",
    "common.adding": "Verificando…",
    "common.saving": "Salvando…",
    "common.loading": "Carregando…",
    "footer.starting": "Iniciando núcleo…",
    "footer.private": "sem nuvem · sem telemetria",
    "drivers.title": "Drivers de impressora disponíveis",
    "drivers.description": "Este processo desktop invoca o núcleo Rust diretamente; não há um servidor local.",
    "drivers.empty": "Nenhum driver está registrado.",
    "removal.title": "Remover {name}?",
    "removal.description": "Isso remove o perfil local e suas credenciais armazenadas. A impressora não é alterada.",
    "removal.confirm": "Remover perfil",
    "removal.error": "Não foi possível remover este perfil.",
    "addition.title": "Adicionar uma impressora",
    "addition.description": "A impressora deve responder antes que o perfil local seja salvo.",
    "addition.name": "Nome do perfil",
    "addition.driver": "Driver",
    "addition.host": "Host ou URL base",
    "addition.serial": "Número de série",
    "addition.model": "Modelo da impressora",
    "addition.modelPending": "Identificado na conexão",
    "addition.modelHint": "Detectado a partir da impressora; não editável.",
    "addition.timeout": "Tempo limite de conexão",
    "addition.timeoutHint": "Use um número inteiro positivo seguido de ms, s, m ou h, por exemplo 1500ms ou 10s.",
    "addition.timeoutInvalid": "Insira uma duração positiva válida, por exemplo 10s.",
    "addition.accessCode": "Código de acesso",
    "addition.accessCodeKeep": "Código de acesso (deixe em branco para manter o atual)",
    "addition.insecure": "Aceitar um certificado TLS não confiável",
    "addition.confirm": "Verificar e salvar",
    "addition.error": "Não foi possível salvar este perfil.",
    "addition.discover": "Encontrar impressoras Bambu nesta rede",
    "addition.useDiscovery": "Usar esta impressora",
    "addition.discardTitle": "Descartar alterações da impressora?",
    "addition.discardDescription": "As informações de perfil inseridas serão perdidas.",
    "addition.discardConfirm": "Descartar alterações",
    "tls.title": "Certificado TLS",
    "tls.description": "Capture e revise o certificado da impressora antes de substituir a fixação local.",
    "tls.refresh": "Capturar novo certificado",
    "tls.confirmTitle": "Substituir a fixação TLS de {name}?",
    "tls.confirmDescription": "Revise esta impressão digital antes de substituir a fixação armazenada. Nenhum comando é enviado à impressora.",
    "tls.confirm": "Capturar e substituir fixação",
    "dashboard.emptyTitle": "Escolha uma impressora para começar.",
    "dashboard.emptyDescription": "Adicione um perfil local e selecione-o para inspecionar somente os recursos que o driver pode fornecer com segurança.",
    "dashboard.title": "Área ao vivo",
    "dashboard.refresh": "Atualizar agora",
    "dashboard.refreshing": "Atualizando…",
    "dashboard.state": "Estado",
    "dashboard.job": "Trabalho",
    "dashboard.progress": "Progresso",
    "dashboard.noJob": "Nenhuma impressão ativa",
    "dashboard.temperature": "Temperaturas",
    "dashboard.cameraUnavailable": "A mídia da câmera não está disponível até que este driver tenha um transporte de câmera verificado.",
    "dashboard.cameraPreview": "A prévia da câmera não está em execução.",
    "dashboard.cameraStream": "Iniciar visualização ao vivo",
    "dashboard.cameraSnapshot": "Capturar imagem",
    "dashboard.files": "Arquivos da impressora",
    "dashboard.loadFiles": "Carregar arquivos",
    "dashboard.noFiles": "Nenhum arquivo foi informado na raiz gcodes.",
    "dashboard.fileCount": "{count} entradas de arquivo",
    "dashboard.moreFiles": "mais {count} na impressora — abrir Arquivos",
    "dashboard.jobs": "Controles de impressão",
    "dashboard.print": "Imprimir",
    "dashboard.pause": "Pausar",
    "dashboard.resume": "Retomar",
    "dashboard.cancel": "Cancelar impressão",
    "dashboard.emergency": "Parada de emergência",
    "dashboard.actionError": "A ação da impressora não foi enviada.",
    "dashboard.monitoring": "Monitor de impressoras configuradas · atualização local a cada 5 segundos",
    "dashboard.monitoringError": "Sem status ao vivo",
    "dashboard.cliOnly": "Transferência de arquivos e movimento avançado continuam disponíveis na CLI até a integração da seleção nativa de arquivos.",
    "dashboard.nozzle": "Bico",
    "dashboard.bed": "Mesa",
    "dashboard.decrease": "Diminuir",
    "dashboard.increase": "Aumentar",
    "dashboard.fan": "Ventilação da peça",
    "dashboard.motion": "Movimento",
    "dashboard.home": "Referenciar todos os eixos",
    "job.title": "{action} esta impressão?",
    "job.description": "Isso envia um comando que altera o estado para a impressora local selecionada.",
    "job.confirm": "Confirmar ação",
    "job.error": "A ação da impressora falhou.",
    "common.sending": "Enviando…",
    "diagnostics.title": "Diagnóstico com dados ocultos",
    "diagnostics.description": "Este relatório exclui nomes de impressora, hosts, números de série, credenciais, caminhos locais e conteúdo de protocolo.",
    "diagnostics.redacted": "Identificadores são ocultados por padrão.",
    "diagnostics.noReport": "Nenhum relatório de diagnóstico está disponível.",
    "diagnostics.open": "Diagnóstico",
    "nav.ariaLabel": "Navegação do espaço de trabalho",
    "nav.printers": "Impressoras",
    "nav.settings": "Configuração",
    "nav.files": "Arquivos",
    "nav.cameras": "Câmeras",
    "camerasView.description": "Câmeras IP que as impressoras podem exibir no lugar da câmera embutida.",
    "camerasView.add": "Adicionar câmera",
    "camerasView.edit": "Editar câmera",
    "camerasView.actions": "Ações da câmera",
    "camerasView.remove": "Remover câmera",
    "camerasView.empty": "Nenhuma câmera ainda",
    "camerasView.emptyHint": "Adicione uma câmera Tapo para acompanhar uma impressora de outro ângulo.",
    "camerasView.formDescription": "O Melt se conecta à câmera para verificar estas configurações antes de salvar.",
    "camerasView.username": "Usuário da Conta da Câmera",
    "camerasView.password": "Senha da Conta da Câmera",
    "camerasView.passwordKeep": "Senha da Conta da Câmera (deixe em branco para manter a atual)",
    "camerasView.rtspPort": "Porta RTSP",
    "camerasView.printers": "Impressoras vinculadas",
    "camerasView.printersHint": "Uma impressora vinculada pode trocar o cartão da câmera para esta câmera.",
    "camerasView.notLinked": "Não vinculada",
    "camerasView.connectionHint": "Use a Conta da Câmera do app Tapo, não o login da nuvem. Ative a Compatibilidade com Terceiros se o firmware tiver essa opção, desative o modo de privacidade e feche outros visualizadores se o limite de transmissões for atingido.",
    "camerasView.saved": "Câmera salva",
    "camerasView.removed": "Câmera removida",
    "camerasView.passwordNotDeleted": "Câmera removida, mas a senha não pôde ser apagada do chaveiro.",
    "camerasView.removeTitle": "Remover {name}?",
    "camerasView.removeDescription": "Isso remove a câmera, a senha armazenada e os vínculos com impressoras. A câmera em si não é alterada.",
    "camerasView.quality": "Qualidade da transmissão",
    "camerasView.qualityHigh": "Alta",
    "camerasView.qualityLow": "Baixa",
    "camerasView.feed": "Fonte da câmera",
    "camerasView.builtInFeed": "Câmera embutida",
    "nav.plugs": "Tomadas inteligentes",
    "plugsView.description": "Tomadas inteligentes que alimentam impressoras e câmeras. O Melt lê o estado de cada relé e pode ligá-lo ou desligá-lo.",
    "plugsView.add": "Adicionar tomada inteligente",
    "plugsView.edit": "Editar tomada inteligente",
    "plugsView.actions": "Ações da tomada inteligente",
    "plugsView.remove": "Remover tomada inteligente",
    "plugsView.empty": "Nenhuma tomada inteligente ainda",
    "plugsView.emptyHint": "Adicione uma Tapo P110 para ver e controlar a energia de uma impressora ou câmera.",
    "plugsView.formDescription": "O Melt se conecta à tomada para verificar estas configurações antes de salvar.",
    "plugsView.username": "E-mail da conta TP-Link",
    "plugsView.host": "Host ou endereço IP",
    "plugsView.nameHint": "Letras, números, pontos, hifens e sublinhados; sem espaços. Salvo em minúsculas.",
    "plugsView.password": "Senha da conta TP-Link",
    "plugsView.passwordKeep": "Senha da conta TP-Link (deixe em branco para manter a atual)",
    "plugsView.printers": "Impressoras alimentadas",
    "plugsView.cameras": "Câmeras alimentadas",
    "plugsView.attachmentsHint": "Escolha o que fica sem energia quando esta tomada for desligada.",
    "plugsView.attachedNone": "Nada conectado",
    "plugsView.connectionHint": "Use o e-mail e a senha da sua conta TP-Link, os mesmos do app Tapo. No app Tapo, ative a Compatibilidade com Terceiros na tomada. O Melt fala com a tomada diretamente na sua rede.",
    "plugsView.saved": "Tomada inteligente salva",
    "plugsView.removed": "Tomada inteligente removida",
    "plugsView.passwordNotDeleted": "Tomada inteligente removida, mas a senha não pôde ser apagada do chaveiro.",
    "plugsView.attachmentsFailed": "Tomada salva, mas alguns vínculos não puderam ser atualizados.",
    "plugsView.removeTitle": "Remover {name}?",
    "plugsView.removeDescription": "Isso remove a tomada inteligente, a senha salva e os vínculos com impressoras e câmeras. A tomada em si não é alterada e mantém o estado de energia atual.",
    "plugsView.relayOn": "Relé ligado",
    "plugsView.relayOff": "Relé desligado",
    "plugsView.relayUnknown": "Relé desconhecido",
    "plugsView.lastKnown": "Último estado conhecido: {state}",
    "plugsView.stale": "desatualizado",
    "plugsView.observed": "Observado {time}",
    "plugsView.power": "{watts} W",
    "plugsView.noReading": "Aguardando a primeira leitura",
    "plugsView.connection.unknown": "Ainda não verificada",
    "plugsView.connection.online": "Conectada",
    "plugsView.connection.unreachable": "Inacessível",
    "plugsView.connection.authFailed": "Falha no login",
    "plugControl.editCredentials": "Editar credenciais",
    "plugsView.connection.locked": "Bloqueada",
    "plugsView.connection.unsupported": "Dispositivo não suportado",
    "plugControl.on": "Ligar",
    "plugControl.off": "Desligar",
    "plugControl.turnOnLabel": "Ligar {name}",
    "plugControl.turnOffLabel": "Desligar {name}",
    "plugControl.offTitle": "Desligar {name}?",
    "plugControl.offDescription": "Isso corta a energia imediatamente, sem encerrar nada com segurança. Impressoras: {printers}. Câmeras: {cameras}.",
    "plugControl.none": "nenhuma",
    "plugControl.working": "Aguardando a confirmação da tomada...",
    "plugControl.checkStatus": "Verificar status",
    "plugControl.checkStatusLabel": "Verificar o status da tomada {name}",
    "plugControl.activity.printing": "imprimindo",
    "plugControl.activity.paused": "pausada",
    "plugControl.activity.heating": "aquecendo",
    "plugControl.activity.drying": "secando",
    "errors.plugInvalidUsername": "Informe o e-mail da conta TP-Link, sem aspas nem caracteres de controle.",
    "errors.plugInvalidPassword": "A senha não pode ficar vazia nem conter caracteres de controle.",
    "errors.plugInvalidTimeout": "O tempo limite da tomada inteligente é inválido. Use uma duração como 10s.",
    "errors.plugNotFound": "Tomada inteligente não encontrada.",
    "errors.plugExists": "Já existe uma tomada inteligente com este nome.",
    "errors.plugNotLinked": "Esta tomada inteligente não está vinculada a essa impressora ou câmera.",
    "errors.plugAuthFailed": "A tomada rejeitou o e-mail ou a senha da conta TP-Link. O Melt não tentará de novo sozinho; confira os dados e tente outra vez.",
    "errors.plugCredentialMismatch": "Esta tomada rejeitou os dados da conta, mesmo que outra tomada os aceite. Confira maiúsculas e minúsculas do e-mail. Se funcionarem em outra tomada, redefina esta tomada e adicione-a novamente no app Tapo via Bluetooth com todos os outros dispositivos Tapo desligados.",
    "errors.plugCompatibilityDisabled": "A tomada recusou a conexão. Ative a Compatibilidade com Terceiros nela, no app Tapo.",
    "errors.plugLocked": "A tomada bloqueou temporariamente os logins após tentativas falhas. Aguarde alguns minutos e tente de novo.",
    "errors.plugUnsupportedDevice": "Este dispositivo não é uma tomada inteligente suportada. Apenas a Tapo P110 é suportada.",
    "errors.plugIdentityUnverified": "A identidade desta tomada ainda não foi verificada. Confira o endereço, edite a tomada e informe a senha para verificá-la antes de ligar ou desligar.",
    "errors.plugIdentityMismatch": "Este endereço pertence a outra tomada. Confira o endereço da tomada original antes de ligar ou desligar.",
    "errors.plugUnsupportedProtocol": "A tomada usa um protocolo que o Melt não suporta.",
    "errors.plugUnreachable": "Não foi possível acessar a tomada inteligente. Verifique se ela está ligada e na mesma rede.",
    "errors.plugDeviceRejected": "A tomada recusou a solicitação. Se era um comando de liga/desliga, ele não foi aplicado.",
    "errors.plugTimeout": "A tomada inteligente não respondeu a tempo.",
    "errors.plugPowerUnconfirmed": "O Melt não conseguiu confirmar o estado do relé após enviar o comando. Verifique a tomada antes de tentar de novo.",
    "errors.plugPowerMismatch": "A tomada respondeu com um estado de relé diferente do solicitado.",
    "errors.plugProfileChanged": "Esta tomada inteligente mudou. Recarregue e confira as configurações e os vínculos antes de tentar de novo.",
    "errors.plugPasswordUnavailable": "A senha salva da tomada inteligente não está disponível. Edite a tomada e informe-a novamente.",
    "errors.plugKeychainFailed": "O Melt não consegue acessar o chaveiro do sistema e, por isso, não consegue ler nem salvar a senha da tomada inteligente. Desbloqueie o chaveiro e tente novamente.",
    "errors.plugConfigUnwritable": "Não foi possível salvar a configuração da tomada inteligente.",
    "errors.plugConfigUnreadable": "Não foi possível ler a configuração da tomada inteligente.",
    "errors.plugInvalidHost": "O host da tomada inteligente não é válido.",
    "errors.plugMissingName": "Informe um nome para a tomada inteligente.",
    "errors.plugInvalidName": "Nomes de tomadas inteligentes aceitam letras, números, pontos, hifens e sublinhados, sem espaços (por exemplo dakota-p110).",
    "errors.plugInvalidTarget": "Escolha exatamente uma impressora ou câmera.",
    "errors.internalError": "Ocorreu um erro interno. Tente de novo.",
    "nav.groupSections": "Seções",
    "nav.selectPrinter": "Selecionar impressora",
    "status.idle": "Ociosa",
    "status.onlineIdle": "Online · ociosa",
    "status.onlineBusy": "Online · ocupada",
    "status.synchronizing": "Sincronizando",
    "status.reconnecting": "Reconectando",
    "status.offlineLabel": "Offline",
    "status.errorLabel": "Erro",
    "status.busyLabel": "Ocupada",
    "control.printerActions": "Ações da impressora",
    "control.signalExcellent": "Sinal excelente",
    "control.signalGood": "Sinal bom",
    "control.signalWeak": "Sinal fraco",
    "control.signalNone": "Sem sinal",
    "control.unavailableTitle": "Impressora indisponível",
    "control.unavailableDescription": "O Melt não consegue alcançar esta impressora no momento. Verifique a conexão da impressora e tente novamente.",
    "control.checkKeychain": "Verificar chaveiro",
    "control.keychainAvailable": "O chaveiro está disponível. Tente conectar à impressora novamente.",
    "control.awaitingTitle": "Aguardando a primeira amostra de status",
    "control.awaitingDescription": "O Melt está estabelecendo o heartbeat da impressora. A telemetria aparece assim que uma amostra chegar.",
    "control.presets": "Predefinições de material",
    "control.presetOff": "Resfriar",
    "control.presetApplied": "Alvos de {name} solicitados",
    "control.presetCooling": "Resfriamento solicitado",
    "control.refreshConnection": "Atualizar conexão",
    "control.reconnecting": "Tentando reconectar à impressora",
    "control.faults": "Alertas da impressora",
    "control.faultUnrecoverable": "não recuperável",
    "control.faultSeverityError": "Ação necessária",
    "control.faultSeverityWarning": "Atenção",
    "control.faultSeverityInfo": "Status",
    "control.faultGuide": "Guia de solução de problemas",
    "control.currentJob": "Trabalho atual",
    "control.complete": "{percent}% concluído",
    "control.preparing": "Preparando — aquecendo e nivelando",
    "control.remaining": "faltam {duration}",
    "control.almostComplete": "Quase concluído",
    "control.timeUnavailable": "Estimativa de tempo indisponível",
    "control.layer": "Camada {current} / {total}",
    "control.plateOf": "placa {index} de {total}",
    "control.plate": "placa {index}",
    "control.cancelRequested": "Cancelamento solicitado. A impressora está concluindo o movimento atual.",
    "control.jobPaused": "Trabalho pausado",
    "control.jobResumed": "Trabalho retomado",
    "control.chamber": "Câmara",
    "control.decreaseTemp": "Diminuir a temperatura alvo de {sensor}",
    "control.increaseTemp": "Aumentar a temperatura alvo de {sensor}",
    "control.setTemp": "Temperatura alvo para {sensor}",
    "control.fans": "Ventoinhas",
    "control.fanPartCooling": "Peças",
    "control.fanAuxiliary": "Aux",
    "control.fanHeatbreak": "Heatbreak",
    "control.fanHotend": "Hotend",
    "control.fanExhaust": "Exaustão",
    "control.fanChamber": "Câmara",
    "control.fanMainboard": "Placa controladora",
    "control.fanHeat": "Aquecimento",
    "control.fanHotendSecondary": "Hotend 2",
    "control.fanAuxiliarySecondary": "Auxiliar 2",
    "control.fanPower": "Potência da ventoinha: {fan}",
    "control.lights": "Luzes",
    "control.lamp": "Lâmpada",
    "control.workLight": "Luz de trabalho",
    "control.chamberLight": "Luz da câmara",
    "control.auxLight": "Luz auxiliar",
    "control.lightOn": "Acesa",
    "control.lightOff": "Apagada",
    "control.lightFlashing": "Piscando",
    "control.lightUnknown": "Desconhecida",
    "control.nozzleLeft": "Bico esquerdo",
    "control.nozzleRight": "Bico direito",
    "control.telemetryOnly": "Somente telemetria",
    "control.availableWhenIdle": "Disponível com a impressora ociosa",
    "control.stepSize": "Tamanho do passo",
    "control.feedRate": "Velocidade de avanço",
    "control.homingStarted": "Referenciamento dos eixos iniciado",
    "control.moved": "{axis} movido {distance}",
    "control.jogUnsupported": "Este driver não suporta movimento manual",
    "control.jogAxis": "Mover {axis}",
    "control.fanSet": "Ventoinha {fan} ajustada para {percent}%",
    "control.lightSet": "{light} {state}",
    "control.speedProfile": "Perfil de velocidade",
    "control.speedSilent": "Silencioso",
    "control.speedStandard": "Padrão",
    "control.speedSport": "Esportivo",
    "control.speedLudicrous": "Absurdo",
    "control.speedSet": "Perfil de velocidade definido como {profile}",
    "control.fanAuto": "Automático",
    "control.fanOff": "Desligado",
    "control.airductMode": "Modo do duto de ar",
    "control.airductCooling": "Resfriamento",
    "control.airductHeating": "Aquecimento",
    "control.airductFullCooling": "Resfriamento total",
    "control.airductFilter": "Filtro de ar",
    "control.airductPrinting": "Não é possível mudar o modo durante a impressão",
    "control.airductSet": "Duto de ar atualizado",
    "control.extruder": "Extrusora",
    "control.extruderLeft": "Esquerda",
    "control.extruderRight": "Direita",
    "control.extruderSelected": "Extrusora {extruder} selecionada",
    "control.extrude": "Extrudar",
    "control.retract": "Retrair",
    "control.extruded": "Filamento movido {distance}",
    "control.extrudeNeedsHeat": "Aqueça o bico a pelo menos 170 °C para mover o filamento.",
    "control.extruderLocked": "Controles disponíveis com a impressora ociosa ou em pausa.",
    "control.extruderUnknown": "Selecione um bico para mover o filamento.",
    "control.nozzleUnavailable": "Aguardando a temperatura do bico.",
    "control.rackPosition": "Posição do rack",
    "control.hotends": "Rack de hotends",
    "control.rackRowA": "Fileira A",
    "control.rackRowB": "Fileira B",
    "control.rackHome": "Início",
    "control.rackBusy": "Rack em movimento",
    "control.rackReadAll": "Ler todos os hotends",
    "control.rackReading": "Lendo hotends…",
    "control.rackMoveTitle": "Mover o rack de hotends para {position}?",
    "control.rackMoveDescription": "O cabeçote e o rack de {name} podem se mover. Mantenha as mãos longe da câmara.",
    "control.rackMoveConfirm": "Mover",
    "control.rackSent": "Comando do rack de hotends enviado",
    "control.hotendEmpty": "Vazio",
    "control.hotendUnknown": "Não identificado",
    "control.hotendError": "Erro no hotend",
    "control.hotendUsed": "{duration} de uso",
    "control.flowStandard": "Padrão",
    "control.flowHighFlow": "Alto fluxo",
    "control.flowUFlow": "U-flow",
    "control.flowEFlow": "E-flow",
    "control.materialStainlessSteel": "Aço inoxidável",
    "control.materialHardenedSteel": "Aço endurecido",
    "control.materialTungstenCarbide": "Carboneto de tungstênio",
    "control.emergencyStopSent": "Parada de emergência enviada",
    "control.observedAt": "há {seconds}s",
    "control.observedAtTitle": "Idade da última leitura recebida da impressora",
    "firmware.title": "Firmware e software",
    "firmware.description": "Compare as versões instaladas com evidências da impressora, do catálogo e públicas. O Melt nunca instala atualizações.",
    "firmware.backToPrinters": "Voltar para impressoras",
    "firmware.available": "Atualização disponível",
    "firmware.current": "Atual",
    "firmware.unknown": "Disponibilidade desconhecida",
    "firmware.unsupported": "Indisponível",
    "firmware.checkAgain": "Atualizar",
    "firmware.checkPublicCatalogue": "Consultar também o Bambu.com",
    "firmware.modelRequired": "Defina o modelo da impressora para consultar o catálogo público de firmware da Bambu. A Bambu publica firmware por modelo, então não há o que consultar sem ele.",
    "firmware.checking": "Verificando atualizações disponíveis…",
    "firmware.checkFailed": "A verificação de atualizações falhou.",
    "firmware.klipperScope": "Esta verificação cobre o software Klipper via Moonraker. O firmware da placa controladora não é verificado.",
    "firmware.printerFirmware": "Firmware principal",
    "firmware.accessoryFirmware": "Firmware de acessório",
    "firmware.module.printer": "Firmware da impressora",
    "firmware.module.mainBoard": "Placa principal",
    "firmware.module.motionController": "Controlador de movimento",
    "firmware.module.motionSubController": "Subcontrolador de movimento",
    "firmware.module.toolhead": "Cabeçote",
    "firmware.module.extensionBoard": "Placa de extensão",
    "firmware.module.amsHub": "Hub do AMS",
    "firmware.module.hotend": "Hotend",
    "firmware.module.rackHotend": "Hotend do rack {unit}",
    "firmware.module.ams": "AMS ({unit})",
    "firmware.module.amsLite": "AMS lite ({unit})",
    "firmware.module.ams2Pro": "AMS 2 Pro ({unit})",
    "firmware.module.amsHt": "AMS HT ({unit})",
    "firmware.printerSoftware": "Software da impressora",
    "firmware.installed": "Instalado",
    "firmware.advertised": "Anunciado",
    "firmware.required": "Obrigatória",
    "firmware.lastChecked": "Última verificação em {date}",
    "firmware.stale": "Resultado armazenado — confirmação há mais de 24 horas",
    "firmware.updateAvailable": "Atualização disponível",
    "firmware.requiredUpdate": "Atualização obrigatória",
    "firmware.assessment": "Avaliação",
    "firmware.assessmentRequired": "Atualização obrigatória",
    "firmware.assessmentDeviceCatalogue": "Catálogo do dispositivo é mais recente",
    "firmware.assessmentPublicRelease": "Versão pública estável é mais recente",
    "firmware.assessmentConfirmed": "Atualização confirmada pela impressora",
    "firmware.assessmentCurrent": "Atual contra as fontes consultadas",
    "firmware.assessmentConflict": "As fontes divergem",
    "firmware.assessmentUnknown": "Nenhuma versão mais recente encontrada",
    "firmware.sourcePrinter": "Anunciado pela impressora",
    "firmware.sourceDeviceCatalogue": "Catálogo do dispositivo",
    "firmware.sourcePublicStable": "Versão pública estável",
    "firmware.deviceCatalogue": "Catálogo do dispositivo",
    "firmware.publicStable": "Versão pública estável",
    "firmware.modules": "módulos",
    "firmware.evidence": "Evidências",
    "firmware.comparable": "com evidência",
    "firmware.noComparable": "Nenhuma versão comparável nas fontes consultadas",
    "firmware.sourceSuccess": "verificada",
    "firmware.sourceEmpty": "sem versão comparável",
    "firmware.sourceFailed": "indisponível",
    "firmware.sourceDisabled": "desativada",
    "firmware.sourceUnsupported": "não suportada",
    "camera.title": "Câmera",
    "camera.live": "AO VIVO",
    "camera.snapshotLabel": "CAPTURA",
    "camera.loading": "CARREGANDO…",
    "camera.refresh": "Atualizar câmera",
    "camera.snapshot": "Salvar captura",
    "camera.maximize": "Maximizar câmera",
    "camera.exitFullscreen": "Sair da tela cheia",
    "camera.unavailable": "Câmera indisponível",
    "camera.checkConnection": "Verifique a conexão da impressora e tente novamente.",
    "camera.checkCameraConnection": "Verifique a conexão da câmera e tente novamente.",
    "camera.refreshFeed": "Atualizar transmissão",
    "camera.restored": "Conexão da câmera restabelecida",
    "camera.snapshotSaved": "Captura salva",
    "camera.transport.webrtc": "Reproduzindo o vídeo H.264 via WebRTC.",
    "camera.transport.webcodecs": "Reproduzindo o vídeo H.264 usando WebCodecs.",
    "camera.transport.mjpeg": "Reproduzindo o vídeo como uma sequência de imagens JPEG.",
    "materials.title": "Carretéis de filamento",
    "materials.externalSpool": "Carretel externo",
    "materials.slotExternal": "EXT",
    "materials.active": "Ativo",
    "materials.ready": "Pronto",
    "materials.humidity": "Umidade",
    "materials.humidityIndex": "Nível {index}/5 (1 seco, 5 úmido)",
    "materials.empty": "Vazio",
    "materials.unknownFilament": "Material desconhecido",
    "materials.presenceUnknown": "Presença física do carretel desconhecida",
    "materials.approximate": "Aproximadamente",
    "materials.externalHolder": "Carretel externo ({id})",
    "materials.temperature": "Temperatura",
    "materials.colorLabel": "Cor aproximada: {name} ({hex})",
    "materials.color.unknown": "Cor desconhecida",
    "materials.color.black": "Preto",
    "materials.color.white": "Branco",
    "materials.color.gray": "Cinza",
    "materials.color.red": "Vermelho",
    "materials.color.orange": "Laranja",
    "materials.color.yellow": "Amarelo",
    "materials.color.green": "Verde",
    "materials.color.lime": "Verde-lima",
    "materials.color.cyan": "Ciano",
    "materials.color.teal": "Verde-azulado",
    "materials.color.blue": "Azul",
    "materials.color.purple": "Roxo",
    "materials.color.magenta": "Magenta",
    "materials.color.pink": "Rosa",
    "materials.color.brown": "Marrom",
    "drying.actions": "Ações de secagem",
    "drying.dry": "Secar…",
    "drying.start": "Iniciar secagem",
    "drying.stop": "Parar secagem",
    "drying.temperature": "Temperatura",
    "drying.hours": "Duração",
    "drying.remaining": "Secando · faltam {time}",
    "drying.target": "alvo {temperature}\u00a0°C",
    "drying.started": "{unit}: secagem iniciada",
    "drying.stopped": "{unit}: secagem interrompida",
    "drying.startTitle": "Iniciar secagem?",
    "drying.startDescription": "{unit} aquecerá a {temperature} °C por {hours} h.",
    "drying.startConfirm": "Iniciar",
    "drying.stopTitle": "Parar secagem?",
    "drying.stopDescription": "{unit} interromperá o ciclo de secagem.",
    "drying.stopConfirm": "Parar",
    "drying.status.off": "Desligado",
    "drying.status.checking": "Verificando",
    "drying.status.drying": "Secando",
    "drying.status.cooling": "Resfriando",
    "drying.status.stopping": "Parando",
    "drying.status.error": "Erro",
    "drying.status.heatOutOfControl": "Aquecimento fora de controle",
    "drying.status.unknown": "Desconhecido",
    "drying.blocked.printer_busy": "Impressora ocupada",
    "drying.blocked.insufficient_power": "Energia insuficiente",
    "drying.blocked.ams_busy": "AMS ocupado",
    "drying.blocked.filament_at_outlet": "Retraia o filamento da saída do AMS",
    "drying.blocked.already_starting": "Já iniciando",
    "drying.blocked.unsupported_in_2d_mode": "Indisponível no modo 2D",
    "drying.blocked.already_drying": "Já secando",
    "drying.blocked.firmware_upgrading": "Atualizando firmware do AMS",
    "drying.blocked.external_power_required": "Conecte o adaptador de energia externo do AMS",
    "drying.blocked.unknown": "A impressora recusou iniciar a secagem",
    "printersView.title": "Gerenciamento de impressoras",
    "printersView.description": "Descubra e mantenha as impressoras disponíveis na sua rede local.",
    "printersView.discover": "Descobrir impressoras",
    "printersView.totalPrinters": "Total de impressoras",
    "printersView.online": "Online",
    "printersView.printingNow": "Imprimindo agora",
    "printersView.emptyTitle": "Nenhuma impressora conectada",
    "printersView.emptyDescription": "Descubra uma impressora na sua rede local para começar a monitorar trabalhos e materiais.",
    "printersView.scan": "Buscar na rede local",
    "printersView.removePrinter": "Remover impressora",
    "printersView.serialHidden": "Número de série oculto",
    "printersView.showSerialNamed": "Mostrar número de série de {name}",
    "printersView.hideSerialNamed": "Ocultar número de série de {name}",
    "printersView.status": "Status",
    "printersView.host": "Host",
    "printersView.discoveredHost": "Host descoberto (não aplicado)",
    "printersView.useDiscoveredHost": "Usar este endereço",
    "printersView.editPrinter": "Editar impressora",
    "printersView.firmware": "Firmware",
    "printersView.tlsVerification": "Verificação TLS",
    "printersView.openControl": "Abrir controle",
    "printersView.refreshCertificate": "Atualizar certificado",
    "printersView.refreshCertificateNamed": "Atualizar certificado de {name}",
    "printersView.addAnother": "Adicionar outra impressora",
    "printersView.scanComplete": "Busca de descoberta concluída",
    "printersView.discovered": "1 impressora descoberta",
    "printersView.unknownModel": "modelo não reconhecido",
    "printersView.modelName": "Nome do modelo",
    "printersView.removed": "Impressora removida",
    "printersView.tlsRefreshRequested": "Atualização do certificado TLS solicitada",
    "printersView.scanning": "Buscando…",
    "settingsView.description": "Escolha como o Melt mantém você informado e quais ferramentas estão disponíveis para a sua equipe.",
    "settingsView.notifications": "Notificações",
    "settingsView.firmwareSources": "Fontes de firmware",
    "settingsView.publicFirmwareCatalogue": "Catálogo público da Bambu",
    "settingsView.publicFirmwareCatalogueDescription": "Permitir consultas HTTPS às páginas públicas de firmware estável da Bambu. Nenhum login ou credencial da impressora é enviado.",
    "settingsView.notifyDrying": "Secagem do AMS concluída",
    "settingsView.notifyDryingDescription": "Avisar quando um AMS terminar de secar o filamento.",
    "settingsView.notifyComplete": "Impressão concluída",
    "settingsView.notifyCompleteDescription": "Mostrar uma notificação quando uma impressão terminar.",
    "settingsView.notifyFailure": "Falha de impressão",
    "settingsView.notifyFailureDescription": "Mostrar uma notificação quando uma impressão falhar ou for cancelada.",
    "settingsView.notifyDisconnected": "Impressora desconectada",
    "settingsView.notifyDisconnectedDescription": "Mostrar uma notificação quando a conexão for perdida.",
    "settingsView.slicers": "Aplicativos de fatiamento",
    "settingsView.noSlicers": "Nenhum fatiador configurado.",
    "settingsView.slicerName": "Nome",
    "settingsView.slicerPath": "Caminho do executável",
    "settingsView.slicerPathPlaceholder": "Escolha o executável do fatiador…",
    "settingsView.browse": "Procurar…",
    "settingsView.addSlicer": "Adicionar fatiador",
    "settingsView.slicerNameRequired": "Informe um nome para o fatiador.",
    "settingsView.slicerPathRequired": "Informe o caminho do executável.",
    "settingsView.removeSlicer": "Remover fatiador",
    "settingsView.removeNamedSlicer": "Remover {name}",
    "settingsView.slicerRemoveTitle": "Remover {name}?",
    "settingsView.slicerRemoveDescription": "Isso remove o fatiador do Melt. O aplicativo em si não é afetado.",
    "settingsView.slicerRemoveConfirm": "Remover fatiador",
    "settingsView.presets": "Predefinições de material",
    "settingsView.presetsDescription": "Alvos rápidos oferecidos na visão de controle. Bico até {nozzle} °C, mesa até {bed} °C.",
    "settingsView.presetName": "Material",
    "settingsView.presetNozzle": "Bico °C",
    "settingsView.presetBed": "Mesa °C",
    "settingsView.addPreset": "Adicionar predefinição",
    "settingsView.removePreset": "Remover predefinição",
    "settingsView.removeNamedPreset": "Remover predefinição {name}",
    "settingsView.noPresets": "Nenhuma predefinição configurada.",
    "settingsView.restorePresets": "Restaurar padrões",
    "settingsView.presetRestoreTitle": "Restaurar predefinições padrão?",
    "settingsView.presetRestoreDescription": "Isso substitui todas as suas predefinições pelas padrão e exclui as personalizadas. Essa ação não pode ser desfeita. Alvos já definidos na impressora não são afetados.",
    "settingsView.presetNameRequired": "Informe um nome de material.",
    "settingsView.presetNameTooLong": "Use no máximo {max} caracteres.",
    "settingsView.presetNozzleInvalid": "Informe um número inteiro entre 0 e {max}.",
    "settingsView.presetBedInvalid": "Informe um número inteiro entre 0 e {max}.",
    "settingsView.presetRemoveTitle": "Remover {name}?",
    "settingsView.presetRemoveDescription": "A predefinição some da visão de controle. Alvos já definidos na impressora não são afetados.",
    "settingsView.presetRemoveConfirm": "Remover predefinição",
    "settingsView.appearance": "Aparência",
    "settingsView.theme": "Tema",
    "settingsView.themeSystem": "Sistema",
    "settingsView.themeLight": "Claro",
    "settingsView.themeDark": "Escuro",
    "settingsView.about": "Sobre",
    "settingsView.license": "Licença",
    "settingsView.source": "Código-fonte",
    "settingsView.sourceLink": "Ver código-fonte",
    "settingsView.icon": "Ícone do aplicativo",
    "settingsView.iconCredit": "melt de Paphada, do Noun Project (CC BY 3.0)",
    "settingsView.bambuCompatibility": "Compatibilidade Bambu",
    "settingsView.model": "Modelo",
    "settingsView.authorization": "Autorização",
    "settingsView.cameraTransport": "Transporte da câmera",
    "settingsView.cameraPlayback": "Reprodução da câmera",
    "settingsView.ipCamera": "Câmera IP",
    "settingsView.driver": "Driver",
    "settingsView.linkedPrinters": "Impressoras vinculadas",
    "settingsView.cameraStreams": "Transmissões da câmera",
    "settingsView.cameraStreamValue": "{quality} {transport} (espectadores: {viewers}, reconexões: {reconnects})",
    "settingsView.storageTransport": "Transporte de armazenamento",
    "settingsView.firmwareModules": "Módulos de firmware",
    "settingsView.quirks": "Ajustes de firmware",
    "settingsView.active": "Ativo",
    "settingsView.none": "Nenhum",
    "settingsView.version": "Versão",
    "settingsView.platform": "Plataforma",
    "settingsView.profiles": "Perfis",
    "settingsView.monitor": "Monitor",
    "settingsView.monitorValue": "{workers} workers / {seconds}s",
    "filesView.title": "Biblioteca de arquivos",
    "filesView.description": "Navegue por modelos e diretórios prontos para organizar, fatiar ou imprimir.",
    "filesView.upload": "Adicionar arquivo",
    "filesView.up": "Subir um nível",
    "filesView.changeFolder": "Trocar pasta",
    "filesView.breadcrumb": "Trilha de navegação",
    "filesView.search": "Buscar arquivos",
    "filesView.previewUnavailable": "Pré-visualização 3D indisponível",
    "filesView.previewLoading": "Carregando pré-visualização…",
    "filesView.openPreview": "Visualizar {name}",
    "filesView.filteredBy": "Filtrado por \u201c{term}\u201d · {count} exibidos",
    "filesView.clearSearch": "Limpar busca",
    "filesView.sortBy": "Ordenar por",
    "filesView.sortName": "Nome",
    "filesView.sortSize": "Tamanho",
    "filesView.sortModified": "Modificado",
    "filesView.sortAscending": "Ordenar em ordem crescente",
    "filesView.sortDescending": "Ordenar em ordem decrescente",
    "filesView.folder": "Pasta",
    "filesView.moreActions": "Mais ações do arquivo",
    "filesView.openWith": "Abrir com {name}",
    "filesView.deleteTitle": "Excluir {name}?",
    "filesView.deleteDescription": "Isso remove permanentemente o arquivo deste computador.",
    "filesView.deleteConfirm": "Excluir arquivo",
    "filesView.deleted": "{name} excluído",
    "filesView.printerDeleteTitle": "Excluir {name} da impressora?",
    "filesView.printerDeleteDescription": "Isso remove permanentemente o arquivo do armazenamento da impressora.",
    "filesView.printerDeleteConfirm": "Excluir arquivo",
    "filesView.printerDeleted": "{name} excluído da impressora",
    "filesView.printerDeleteNamed": "Excluir {name} da impressora",
    "filesView.openingIn": "Abrindo {name} no Bambu Studio",
    "filesView.sentToPrinter": "{name} enviado para a impressora",
    "filesView.downloaded": "{name} baixado",
    "filesView.sendToPrinter": "Enviar para a impressora",
    "filesView.send": "Enviar",
    "filesView.copiedToPrinter": "{name} copiado para {printer}",
    "filesView.replaceOnPrinterTitle": "Substituir arquivo na impressora?",
    "filesView.replaceOnPrinterDescription": "{name} já está em {printer}. A substituição não pode ser desfeita.",
    "filesView.replaceOnPrinterConfirm": "Substituir arquivo",
    "filesView.cancelDownload": "Cancelar download de {name}",
    "filesView.downloadCanceled": "Download de {name} cancelado",
    "filesView.downloadFile": "Baixar arquivo",
    "filesView.downloadingPercent": "Baixando… {percent}%",
    "filesView.downloadNamed": "Baixar {name}",
    "filesView.printFile": "Imprimir arquivo",
    "filesView.printNamed": "Imprimir {name}",
    "filesView.type": "Tipo",
    "filesView.size": "Tamanho",
    "filesView.modified": "Modificado",
    "filesView.name": "Nome",
    "filesView.actions": "Ações",
    "filesView.emptyTitle": "Nada por aqui",
    "filesView.emptyDescription": "Este diretório está vazio.",
    "filesView.dragDrop": "ou arraste e solte",
    "filesView.printer": "Impressora",
    "filesView.displayName": "Nome do trabalho",
    "filesView.plate": "Mesa",
    "filesView.noPrinters": "Nenhuma impressora disponível",
    "filesView.printerOffline": "{name} — offline",
    "filesView.uploadedTo": "Arquivo adicionado a {directory}",
    "filesView.uploadedToPrinter": "Arquivos enviados para {name} · {directory}",
    "filesView.notSupported": "A navegação de arquivos não é suportada por esta impressora.",
    "common.delete": "Excluir",
    "common.enabled": "Ativada",
    "common.disabled": "Desativada",
    "common.moreActions": "Mais ações",
    "common.closePanel": "Fechar painel",
    "confirm.cancelTitle": "Cancelar a impressão em {name}?",
    "confirm.cancelDescription": "A impressão para onde está e não pode ser retomada. O filamento já usado é perdido.",
    "confirm.cancelConfirm": "Cancelar impressão",
    "confirm.stopTitle": "Parada de emergência em {name}?",
    "confirm.stopDescription": "Os motores e aquecedores são cortados imediatamente. A impressora pode precisar reiniciar o firmware antes de aceitar comandos novamente.",
    "confirm.stopConfirm": "Parar agora",
    "errors.unknown": "Algo deu errado.",
    "errors.configUnreadable": "Não foi possível ler a configuração da impressora.",
    "errors.configUnwritable": "Não foi possível salvar a configuração da impressora.",
    "errors.discoveryFailed": "A busca por impressoras falhou.",
    "errors.monitorUnavailable": "O monitoramento está indisponível.",
    "errors.networkUnavailable": "O Melt não consegue acessar sua rede local agora.",
    "errors.unsupportedOnAndroid": "Isso ainda não está disponível no Android.",
    "network.permissionTitle": "O acesso à rede local está desativado.",
    "network.permissionDescription": "O Melt precisa dele para alcançar as impressoras no seu Wi-Fi. As impressoras salvas continuam listadas, mas não serão atualizadas até você permitir.",
    "network.allow": "Permitir acesso à rede local",
    "notificationAccess.foreground": "As notificações só chegam enquanto o Melt está aberto na tela.",
    "notificationAccess.ask": "O Android precisa da sua permissão para mostrar as notificações do Melt. Os alertas dentro do Melt aparecem de qualquer forma.",
    "notificationAccess.allow": "Permitir notificações",
    "notificationAccess.settings": "As notificações do Melt estão desativadas nas configurações do Android. Os alertas dentro do Melt continuam aparecendo.",
    "notificationAccess.openSettings": "Abrir configurações do Android",
    "errors.profileNotFound": "Perfil de impressora não encontrado.",
    "errors.profileInvalid": "Perfil de impressora inválido.",
    "errors.profileExists": "Já existe um perfil de impressora com este nome.",
    "errors.profileMissingName": "Informe um nome para a impressora.",
    "errors.profileInvalidName": "Esse nome de impressora não é válido.",
    "errors.profileInvalidHost": "Esse host não é válido.",
    "errors.profileInvalidAccessCode": "Esse código de acesso não é válido.",
    "errors.profileInvalidFingerprint": "Essa impressão digital TLS não é válida.",
    "errors.profileMissingAccessCode": "Este driver exige um código de acesso.",
    "errors.accessCodeUnavailable": "O código de acesso da impressora está ausente. Abra as configurações da impressora e informe-o novamente.",
    "errors.keychainFailed": "O Melt não consegue acessar o chaveiro do sistema e, por isso, não consegue ler o código de acesso desta impressora. Desbloqueie o chaveiro, verifique-o e tente conectar novamente.",
    "errors.keychainUnavailable": "O chaveiro do sistema ainda está bloqueado ou indisponível. Desbloqueie-o na sua sessão de desktop e tente novamente.",
    "errors.tlsCredentialsUnavailable": "As credenciais TLS da impressora estão indisponíveis.",
    "errors.tlsUnconfirmed": "Revise e confirme o novo certificado TLS antes de substituir a impressão digital armazenada.",
    "errors.actionUnconfirmed": "Confirme esta ação antes de enviá-la à impressora.",
    "errors.actionUnsupported": "Ação de impressora não suportada.",
    "errors.jobFileMissing": "Escolha um arquivo antes de iniciar uma impressão.",
    "errors.jobFileInvalid": "Este 3MF não está fatiado ou não contém uma mesa imprimível.",
    "errors.temperatureTargetMissing": "Escolha primeiro uma temperatura alvo.",
    "errors.driverUnsupported": "Este driver não suporta {operation}.",
    "errors.firmwareRefreshRejected": "O Moonraker não pôde atualizar os metadados enquanto a impressora ou o atualizador estava ocupado. O resultado anterior continua visível.",
    "errors.printerAuthFailed": "A autenticação da impressora falhou.",
    "errors.printerSigningRequired": "A impressora exige comandos assinados para {operation}. O Melt não oferece suporte a mutações assinadas; ative o Modo de Desenvolvedor/modo somente LAN.",
    "errors.printerAuthorizationConflict": "Evidências conflitantes de segurança bloqueiam {operation}. Atualize o status e verifique os diagnósticos de Compatibilidade antes de tentar novamente.",
    "errors.printerTimeout": "A impressora expirou durante {operation}.",
    "errors.printerOperationFailed": "A impressora falhou durante {operation}.",
    "errors.printerFileExists": "Já existe um arquivo com este nome na impressora.",
    "errors.fileDestinationDamaged": "O salvamento falhou e não foi possível restaurar o arquivo que você escolheu substituir. O conteúdo anterior está na sua biblioteca como {detail}.",
    "errors.transferCanceled": "O download foi cancelado.",
    "errors.transferFinishing": "O download já está sendo salvo e não pode mais ser cancelado.",
    "errors.printerWrongState": "A impressora está {state} e não suporta {operation} agora.",
    "errors.cameraAccessCodeUnavailable": "A autenticação da câmera está indisponível.",
    "errors.cameraTlsFailed": "A verificação TLS da câmera falhou.",
    "errors.cameraPreviewUnavailable": "A pré-visualização da câmera está indisponível.",
    "errors.cameraInvalidUsername": "O usuário da câmera deve ter de 1 a 64 caracteres, sem aspas, barras invertidas ou caracteres de controle.",
    "errors.cameraInvalidPassword": "A senha da câmera não pode estar vazia nem conter caracteres de controle.",
    "errors.cameraInvalidPort": "A porta RTSP deve estar entre 1 e 65535.",
    "errors.cameraInvalidTimeout": "O tempo limite da câmera é inválido. Use uma duração como 10s.",
    "errors.cameraNotFound": "Câmera não encontrada.",
    "errors.cameraExists": "Já existe uma câmera com esse nome.",
    "errors.cameraNotLinked": "Esta câmera não está vinculada à impressora.",
    "errors.cameraAuthFailed": "A câmera recusou o usuário ou a senha. Use a Conta da Câmera do app Tapo.",
    "errors.cameraDigestRequired": "A câmera ofereceu apenas autenticação Basic, que enviaria a senha em texto puro.",
    "errors.cameraUnreachable": "Não foi possível acessar a câmera. Verifique se ela está ligada, se o modo de privacidade está desativado e se o limite de transmissões não foi atingido.",
    "errors.cameraTimeout": "A câmera não respondeu a tempo.",
    "errors.cameraUnsupportedCodec": "O vídeo da câmera não é H.264.",
    "errors.cameraPasswordUnavailable": "A senha salva da câmera não está disponível. Edite a câmera e informe-a novamente.",
    "errors.preferencesUnreadable": "Não foi possível ler as preferências do aplicativo.",
    "errors.preferencesUnwritable": "Não foi possível salvar as preferências do aplicativo.",
    "errors.slicerNameMissing": "Informe o nome do fatiador.",
    "errors.slicerPathMissing": "Informe o caminho do fatiador.",
    "errors.slicerAlreadyExists": "Já existe um fatiador com este nome.",
    "errors.slicerNotFound": "Fatiador não encontrado.",
    "errors.thumbnailUnsupported": "Este tipo de arquivo não pode ser pré-visualizado.",
    "errors.thumbnailTooLarge": "Este arquivo é grande demais para pré-visualizar.",
    "errors.thumbnailInvalid": "Não foi possível renderizar este modelo.",
    "errors.slicerLaunchFailed": "Não foi possível abrir o arquivo com este fatiador.",
    "errors.jogTargetMissing": "Escolha ao menos um eixo para mover.",
    "errors.fileDestinationUnwritable": "Não é possível gravar no destino escolhido.",
    "errors.fileIntegrityFailed": "O arquivo baixado não passou na verificação de integridade.",
    "errors.libraryUnavailable": "Não foi possível acessar sua biblioteca de arquivos local.",
    "errors.libraryPathInvalid": "Este caminho da biblioteca de arquivos não é válido.",
    "operations.operation": "esta operação",
    "operations.status": "o status",
    "operations.fileList": "a listagem de arquivos",
    "operations.jobStart": "o início de impressões",
    "operations.jobPause": "a pausa de impressões",
    "operations.jobResume": "a retomada de impressões",
    "operations.jobCancel": "o cancelamento de impressões",
    "operations.emergencyStop": "a parada de emergência",
    "operations.cameraSnapshot": "as fotos da câmera",
    "operations.cameraStream": "a transmissão da câmera",
    "operations.temperatureSet": "o controle de temperatura",
    "operations.fanSet": "o controle de ventoinhas",
    "operations.motionHome": "o controle de movimento",
    "operations.motionJog": "o movimento manual",
    "operations.lightSet": "o controle de iluminação",
    "operations.speedSet": "o controle de velocidade",
    "operations.amsDrying": "a secagem do AMS",
    "operations.fileDownload": "o download do arquivo",
    "operations.fileUpload": "o envio do arquivo",
    "operations.verification": "a verificação do perfil",
    "printerState.idle": "ociosa",
    "printerState.printing": "imprimindo",
    "printerState.paused": "pausada",
    "printerState.error": "com erro",
    "printerState.unknown": "em estado desconhecido",
    "status.unknownLabel": "Desconhecido",
    "printersView.tlsVerified": "Verificado",
    "printersView.tlsDisabled": "Desativado"
 }
};

export function preferredLocale(language = navigator.language): Locale {
  return language.toLowerCase().startsWith("pt") ? "pt-BR" : "en";
}

export function translate(locale: Locale, key: MessageKey, values: Record<string, string | number> = {}): string {
  // Codes can arrive from the backend, so an unknown key degrades to the code
  // itself rather than throwing inside a render.
  const template = messages[locale][key] ?? messages.en[key] ?? key;
  return template.replace(/\{(\w+)\}/g, (_, name: string) => String(values[name] ?? `{${name}}`));
}
